use super::*;
use teleaf_core::{
    social::{AdminRole, MemberAction},
    store::ChatPeer,
};

pub fn contacts_panel(b: Bridge, in_chat: Signal<bool>) -> View {
    let tab = signal(0u8); // 0=通讯录, 1=添加联系人, 2=新建群/频道
    let query = signal(String::new());
    let phone = signal(String::new());
    let first_name = signal(String::new());
    let last_name = signal(String::new());
    let group_title = signal(String::new());
    let group_desc = signal(String::new());
    let group_kind = signal(0u8); // 0=超级群, 1=频道, 2=话题群, 3=普通群
    let selected_members = signal(Vec::<i64>::new());

    let tabs = row()
        .gap_1()
        .child(
            chip("通讯录", true, move || tab.set(0))
                .flex_1()
                .test_id("contacts-tab-list"),
        )
        .child(
            chip("添加联系人", false, move || tab.set(1))
                .flex_1()
                .test_id("contacts-tab-add"),
        )
        .child(
            chip("新建群/频道", false, move || tab.set(2))
                .flex_1()
                .test_id("contacts-tab-create"),
        );
    let _ = tabs;

    view()
        .flex_1()
        .gap_2()
        .test_id("contacts-panel")
        .child(dynamic(move || {
            let cur = tab.get();
            row()
                .gap_1()
                .child(
                    chip("通讯录", cur == 0, move || tab.set(0))
                        .flex_1()
                        .test_id("contacts-tab-list"),
                )
                .child(
                    chip("添加联系人", cur == 1, move || tab.set(1))
                        .flex_1()
                        .test_id("contacts-tab-add"),
                )
                .child(
                    chip("新建群/频道", cur == 2, move || tab.set(2))
                        .flex_1()
                        .test_id("contacts-tab-create"),
                )
        }))
        .child(dynamic(move || match tab.get() {
            0 => view()
                .flex_1()
                .gap_2()
                .child(
                    field("搜索联系人姓名或 @用户名…")
                        .max_length(64)
                        .test_id("contacts-search")
                        .value(move || query.get())
                        .on_change(move |v: &str| query.set(v.to_owned())),
                )
                .child(scroll().flex_1().child(dynamic(move || {
                    let q = query.get();
                    b.read(D::OVERLAY | D::CHAT_LIST | D::AVATARS, |s| {
                        if s.social.contacts_loading {
                            return view().py_6().items_center().child(note("正在加载通讯录…"));
                        }
                        let entries = s.contacts_list(&q);
                        if entries.is_empty() {
                            return view().py_6().items_center().child(note("暂无匹配联系人"));
                        }
                        view().gap_1().children(entries.into_iter().map(|c| {
                            let uid = c.user_id;
                            let sub = if !c.username.is_empty() {
                                format!("@{}", c.username)
                            } else if c.online {
                                "在线".into()
                            } else {
                                format!("ID {uid}")
                            };
                            row()
                                .px_2()
                                .py_2()
                                .gap_2()
                                .rounded_xl()
                                .bg(FIELD)
                                .hover(|s| s.bg(SURFACE_HOVER))
                                .test_id(&format!("contact-{uid}"))
                                .on_press(move || {
                                    batch(|| {
                                        b.dispatch(Cmd::StartPrivateChat(uid));
                                        in_chat.set(true);
                                    });
                                })
                                .child(avatar::chat_face(
                                    b,
                                    uid,
                                    &c.name,
                                    c.avatar_file_id,
                                    c.online,
                                    34.,
                                    FIELD,
                                ))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .child(
                                            text(c.name)
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .truncate(),
                                        )
                                        .child(note(sub).truncate()),
                                )
                                .child(
                                    icon_btn(Icon::Trash, "删除联系人", move || {
                                        b.dispatch(Cmd::RemoveContact(uid))
                                    })
                                    .test_id(&format!("contact-del-{uid}")),
                                )
                        }))
                    })
                })))
                .into_element(),
            1 => view()
                .flex_1()
                .gap_2()
                .child(note("通过手机号添加 Telegram 联系人"))
                .child(
                    field("手机号（含国家区号，如 +86138…）")
                        .max_length(32)
                        .test_id("contact-phone")
                        .value(move || phone.get())
                        .on_change(move |v: &str| phone.set(v.to_owned())),
                )
                .child(
                    field("名字（必填）")
                        .max_length(64)
                        .test_id("contact-first")
                        .value(move || first_name.get())
                        .on_change(move |v: &str| first_name.set(v.to_owned())),
                )
                .child(
                    field("姓氏（选填）")
                        .max_length(64)
                        .test_id("contact-last")
                        .value(move || last_name.get())
                        .on_change(move |v: &str| last_name.set(v.to_owned())),
                )
                .child(
                    row().justify_end().child(
                        btn_primary("添加联系人", move || {
                            b.dispatch(Cmd::ImportContact {
                                phone: phone.get_untracked(),
                                first_name: first_name.get_untracked(),
                                last_name: last_name.get_untracked(),
                            });
                            tab.set(0);
                        })
                        .test_id("contact-import-submit"),
                    ),
                )
                .into_element(),
            _ => view()
                .flex_1()
                .gap_2()
                .child(dynamic(move || {
                    let k = group_kind.get();
                    row()
                        .gap_1()
                        .flex_wrap()
                        .child(chip("超级群", k == 0, move || group_kind.set(0)))
                        .child(chip("频道", k == 1, move || group_kind.set(1)))
                        .child(chip("话题群", k == 2, move || group_kind.set(2)))
                        .child(chip("基础群", k == 3, move || group_kind.set(3)))
                }))
                .child(
                    field("群组或频道名称")
                        .max_length(128)
                        .test_id("new-group-title")
                        .value(move || group_title.get())
                        .on_change(move |v: &str| group_title.set(v.to_owned())),
                )
                .child(when(
                    move || group_kind.get() != 3,
                    move || {
                        field("简介（选填）")
                            .max_length(255)
                            .test_id("new-group-desc")
                            .value(move || group_desc.get())
                            .on_change(move |v: &str| group_desc.set(v.to_owned()))
                    },
                ))
                .child(when(
                    move || group_kind.get() == 3,
                    move || {
                        scroll().max_h(px(140.)).child(dynamic(move || {
                            let picked = selected_members.get();
                            let contacts = b.read(D::OVERLAY, |s| s.contacts_list(""));
                            view().gap_1().children(contacts.into_iter().map(|c| {
                                let uid = c.user_id;
                                let on = picked.contains(&uid);
                                chip(&c.name, on, move || {
                                    selected_members.update(|list| {
                                        if let Some(pos) = list.iter().position(|&x| x == uid) {
                                            list.remove(pos);
                                        } else if list.len() < 32 {
                                            list.push(uid);
                                        }
                                    });
                                })
                            }))
                        }))
                    },
                ))
                .child(
                    row().justify_end().child(
                        btn_primary("创建", move || {
                            let k = group_kind.get_untracked();
                            if k == 3 {
                                b.dispatch(Cmd::CreateBasicGroup {
                                    title: group_title.get_untracked(),
                                    user_ids: selected_members.get_untracked(),
                                });
                            } else {
                                b.dispatch(Cmd::CreateSupergroup {
                                    title: group_title.get_untracked(),
                                    description: group_desc.get_untracked(),
                                    is_channel: k == 1,
                                    is_forum: k == 2,
                                });
                            }
                            in_chat.set(true);
                        })
                        .test_id("new-group-submit"),
                    ),
                )
                .into_element(),
        }))
}

pub fn folder_editor_panel(b: Bridge) -> View {
    let initial = b
        .read(D::default(), |s| s.social.folder_editor.clone())
        .unwrap_or_default();
    let draft = signal(initial);
    // Sync when asynchronous getChatFolder response arrives
    effect(move || {
        if let Some(loaded) = b.read(D::OVERLAY, |s| {
            (!s.social.folder_loading)
                .then(|| s.social.folder_editor.clone())
                .flatten()
        }) && loaded.folder_id == draft.with_untracked(|d| d.folder_id)
            && !loaded.name.is_empty()
            && draft.with_untracked(|d| d.included_chat_ids.is_empty() && !d.include_contacts)
        {
            draft.set(loaded);
        }
    });
    view()
        .flex_1()
        .gap_2()
        .test_id("folder-editor")
        .child(
            scroll().flex_1().child(
                view()
                    .gap_2()
                    .child(note("文件夹名称（最多 12 字）"))
                    .child(
                        field("例如：工作、朋友、频道")
                            .max_length(12)
                            .test_id("folder-name-input")
                            .value(move || draft.with(|d| d.name.clone()))
                            .on_change(move |v: &str| {
                                draft.update(|d| d.name = v.chars().take(12).collect());
                            }),
                    )
                    .child(note("包含会话类型"))
                    .child(dynamic(move || {
                        let d = draft.get();
                        view()
                            .gap_1()
                            .child(toggle_switch("联系人", d.include_contacts, move || {
                                draft.update(|x| x.include_contacts = !x.include_contacts)
                            }))
                            .child(toggle_switch(
                                "非联系人",
                                d.include_non_contacts,
                                move || {
                                    draft.update(|x| {
                                        x.include_non_contacts = !x.include_non_contacts
                                    })
                                },
                            ))
                            .child(toggle_switch("群组", d.include_groups, move || {
                                draft.update(|x| x.include_groups = !x.include_groups)
                            }))
                            .child(toggle_switch("频道", d.include_channels, move || {
                                draft.update(|x| x.include_channels = !x.include_channels)
                            }))
                            .child(toggle_switch("机器人", d.include_bots, move || {
                                draft.update(|x| x.include_bots = !x.include_bots)
                            }))
                    }))
                    .child(note("排除规则"))
                    .child(dynamic(move || {
                        let d = draft.get();
                        view()
                            .gap_1()
                            .child(toggle_switch(
                                "排除静音会话",
                                d.exclude_muted,
                                move || draft.update(|x| x.exclude_muted = !x.exclude_muted),
                            ))
                            .child(toggle_switch(
                                "排除已读会话",
                                d.exclude_read,
                                move || draft.update(|x| x.exclude_read = !x.exclude_read),
                            ))
                            .child(toggle_switch(
                                "排除归档会话",
                                d.exclude_archived,
                                move || draft.update(|x| x.exclude_archived = !x.exclude_archived),
                            ))
                    }))
                    .child(note("手动包含指定会话"))
                    .child(dynamic(move || {
                        let included = draft.with(|d| d.included_chat_ids.clone());
                        let chats = b.read(D::CHAT_LIST, |s| {
                            s.store
                                .chat_ids()
                                .take(32)
                                .filter_map(|id| Some((id, s.store.chat(id)?.title.clone())))
                                .collect::<Vec<_>>()
                        });
                        row()
                            .gap_1()
                            .flex_wrap()
                            .children(chats.into_iter().map(|(id, title)| {
                                let on = included.contains(&id);
                                chip(&title, on, move || {
                                    draft.update(|d| {
                                        if let Some(p) =
                                            d.included_chat_ids.iter().position(|&x| x == id)
                                        {
                                            d.included_chat_ids.remove(p);
                                        } else if d.included_chat_ids.len() < 100 {
                                            d.included_chat_ids.push(id);
                                        }
                                    });
                                })
                            }))
                    })),
            ),
        )
        .child(
            row()
                .justify_between()
                .gap_2()
                .child(dynamic(move || {
                    let id = draft.with(|d| d.folder_id)?;
                    Some(
                        btn_danger("删除文件夹", move || {
                            b.dispatch(Cmd::DeleteChatFolder(id))
                        })
                        .test_id("folder-delete-btn"),
                    )
                }))
                .child(
                    row().gap_1().child(cancel(b)).child(
                        btn_primary("保存文件夹", move || {
                            b.dispatch(Cmd::SaveChatFolder(draft.get_untracked()))
                        })
                        .test_id("folder-save-btn"),
                    ),
                ),
        )
}

pub fn group_manage_pane(b: Bridge) -> AnyElement {
    let tab = signal(None::<u8>); // None=收起, 0=成员, 1=邀请链接, 2=入群申请, 3=编辑群资料
    let edit_title = signal(String::new());
    let edit_desc = signal(String::new());
    let link_name = signal(String::new());
    let link_approval = signal(false);

    dynamic(move || {
        let is_group = b.read(D::ACTIVE_CHAT | D::CHAT_INFO, |s| {
            s.store
                .active_chat
                .and_then(|id| s.store.chat(id))
                .is_some_and(|c| {
                    matches!(
                        c.peer,
                        Some(ChatPeer::BasicGroup(_) | ChatPeer::Supergroup(_))
                    )
                })
        });
        if !is_group {
            return None;
        }
        let active_tab = tab.get();
        let header = row()
            .gap_1()
            .flex_wrap()
            .child(
                chip("成员", active_tab == Some(0), move || {
                    if active_tab == Some(0) {
                        tab.set(None);
                    } else {
                        tab.set(Some(0));
                        b.dispatch(Cmd::LoadGroupMembers { more: false });
                    }
                })
                .test_id("group-tab-members"),
            )
            .child(
                chip("邀请链接", active_tab == Some(1), move || {
                    if active_tab == Some(1) {
                        tab.set(None);
                    } else {
                        tab.set(Some(1));
                        b.dispatch(Cmd::LoadInviteLinks);
                    }
                })
                .test_id("group-tab-invites"),
            )
            .child(
                chip("入群申请", active_tab == Some(2), move || {
                    if active_tab == Some(2) {
                        tab.set(None);
                    } else {
                        tab.set(Some(2));
                        b.dispatch(Cmd::LoadJoinRequests);
                    }
                })
                .test_id("group-tab-requests"),
            )
            .child(
                chip("编辑资料", active_tab == Some(3), move || {
                    if active_tab == Some(3) {
                        tab.set(None);
                    } else {
                        if let Some((t, d)) = b.read(D::default(), |s| {
                            let c = s.store.chat(s.store.active_chat?)?;
                            Some((c.title.clone(), c.bio.clone()))
                        }) {
                            edit_title.set(t);
                            edit_desc.set(d);
                        }
                        tab.set(Some(3));
                    }
                })
                .test_id("group-tab-edit"),
            );

        let body = match active_tab {
            Some(0) => Some(b.read(D::CHAT_INFO | D::AVATARS, |s| {
                let members = s.group_member_entries();
                let can_manage = s.social.group_can_manage;
                let has_more = (members.len() as i32) < s.social.group_members_total
                    && !s.social.group_members_loading;
                let mut col = view().gap_1().test_id("group-members-list");
                if s.social.group_members_loading && members.is_empty() {
                    col = col.child(note("正在加载群成员…").py_2());
                } else if members.is_empty() {
                    col = col.child(note("暂无成员数据").py_2());
                } else {
                    for m in members {
                        let uid = m.user_id;
                        let role = m.role;
                        let mut actions_row = row().gap_1();
                        if can_manage && role != AdminRole::Creator {
                            actions_row = actions_row
                                .child(button(
                                    if role == AdminRole::Restricted {
                                        "解禁"
                                    } else {
                                        "禁言"
                                    },
                                    move || {
                                        b.dispatch(Cmd::SetGroupMemberAction {
                                            user_id: uid,
                                            action: if role == AdminRole::Restricted {
                                                MemberAction::Unrestrict
                                            } else {
                                                MemberAction::Mute
                                            },
                                        })
                                    },
                                ))
                                .child(button(
                                    if role == AdminRole::Administrator {
                                        "撤管"
                                    } else {
                                        "设管"
                                    },
                                    move || {
                                        b.dispatch(Cmd::SetGroupMemberAction {
                                            user_id: uid,
                                            action: if role == AdminRole::Administrator {
                                                MemberAction::DemoteAdmin
                                            } else {
                                                MemberAction::PromoteAdmin
                                            },
                                        })
                                    },
                                ))
                                .child(btn_danger("移出", move || {
                                    b.dispatch(Cmd::SetGroupMemberAction {
                                        user_id: uid,
                                        action: MemberAction::Kick,
                                    })
                                }));
                        }
                        col = col.child(
                            view()
                                .p_2()
                                .rounded_xl()
                                .bg(PANEL)
                                .gap_1()
                                .child(
                                    row()
                                        .gap_2()
                                        .items_center()
                                        .child(avatar::face(b, uid, &m.name, m.avatar_file_id, 28.))
                                        .child(
                                            view()
                                                .flex_1()
                                                .min_w(px(0.))
                                                .child(
                                                    text(m.name)
                                                        .text_size(px(13.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .truncate(),
                                                )
                                                .child(note(role.label())),
                                        ),
                                )
                                .child(
                                    (can_manage && role != AdminRole::Creator)
                                        .then_some(actions_row),
                                ),
                        );
                    }
                }
                if has_more {
                    col = col.child(button("加载更多成员", move || {
                        b.dispatch(Cmd::LoadGroupMembers { more: true })
                    }));
                }
                col
            })),
            Some(1) => Some(
                view()
                    .gap_2()
                    .test_id("group-invites-list")
                    .child(
                        field("邀请链接备注（选填）")
                            .max_length(32)
                            .value(move || link_name.get())
                            .on_change(move |v: &str| link_name.set(v.to_owned())),
                    )
                    .child(dynamic(move || {
                        let req_approval = link_approval.get();
                        row()
                            .gap_1()
                            .child(toggle_switch(
                                "需管理员审批",
                                req_approval,
                                move || link_approval.set(!req_approval),
                            ))
                            .child(btn_primary("生成链接", move || {
                                b.dispatch(Cmd::CreateInviteLink {
                                    name: link_name.get_untracked(),
                                    creates_join_request: link_approval.get_untracked(),
                                });
                                link_name.set(String::new());
                            }))
                    }))
                    .child(dynamic(move || {
                        b.read(D::CHAT_INFO, |s| {
                            if s.social.invite_links.is_empty() {
                                return note("暂无邀请链接").into_element();
                            }
                            view()
                                .gap_1()
                                .children(s.social.invite_links.iter().map(|l| {
                                    let url = l.invite_link.clone();
                                    row()
                                        .p_2()
                                        .rounded_lg()
                                        .bg(PANEL)
                                        .gap_2()
                                        .child(
                                            view()
                                                .flex_1()
                                                .min_w(px(0.))
                                                .child(text(l.invite_link.clone()).truncate())
                                                .child(note(format!(
                                                    "{} · 已加入 {} 人",
                                                    if l.name.is_empty() {
                                                        "默认链接"
                                                    } else {
                                                        &l.name
                                                    },
                                                    l.member_count
                                                ))),
                                        )
                                        .child(button("复制", move || {
                                            drop(set_clipboard_text(url.clone()));
                                        }))
                                }))
                                .into_element()
                        })
                    })),
            ),
            Some(2) => Some(b.read(D::CHAT_INFO, |s| {
                if s.social.join_requests.is_empty() {
                    return view()
                        .test_id("group-requests-list")
                        .child(note("暂无待审批入群申请").py_2());
                }
                view().gap_1().test_id("group-requests-list").children(
                    s.social.join_requests.iter().map(|r| {
                        let uid = r.user_id;
                        row()
                            .p_2()
                            .rounded_lg()
                            .bg(PANEL)
                            .gap_2()
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .child(text(r.name.clone()).truncate())
                                    .child(
                                        (!r.bio.is_empty()).then(|| note(r.bio.clone()).truncate()),
                                    ),
                            )
                            .child(btn_primary("通过", move || {
                                b.dispatch(Cmd::ProcessJoinRequest {
                                    user_id: uid,
                                    approve: true,
                                })
                            }))
                            .child(btn_danger("拒绝", move || {
                                b.dispatch(Cmd::ProcessJoinRequest {
                                    user_id: uid,
                                    approve: false,
                                })
                            }))
                    }),
                )
            })),
            Some(3) => Some(
                view()
                    .gap_2()
                    .test_id("group-edit-form")
                    .child(
                        field("群组/频道名称")
                            .max_length(128)
                            .value(move || edit_title.get())
                            .on_change(move |v: &str| edit_title.set(v.to_owned())),
                    )
                    .child(
                        field("简介")
                            .max_length(255)
                            .value(move || edit_desc.get())
                            .on_change(move |v: &str| edit_desc.set(v.to_owned())),
                    )
                    .child(
                        row()
                            .gap_1()
                            .child(button("更换头像", move || {
                                b.spawn(async move {
                                    if let Ok(Some(paths)) =
                                        pick_paths(nsh_core::file_dialog::OpenDialog::files()).await
                                        && let Some(path) = paths.into_iter().next()
                                    {
                                        b.dispatch(Cmd::UpdateChatInfo {
                                            title: None,
                                            description: None,
                                            photo: Some(path),
                                        });
                                    }
                                });
                            }))
                            .child(btn_primary("保存群资料", move || {
                                b.dispatch(Cmd::UpdateChatInfo {
                                    title: Some(edit_title.get_untracked()),
                                    description: Some(edit_desc.get_untracked()),
                                    photo: None,
                                });
                                tab.set(None);
                            })),
                    ),
            ),
            _ => None,
        };

        Some(
            view()
                .rounded_2xl()
                .bg(FIELD)
                .p_2()
                .gap_2()
                .test_id("group-manage-pane")
                .child(note("成员与群管").font_weight(FontWeight::SEMIBOLD).px_1())
                .child(header)
                .child(body),
        )
    })
    .into_element()
}
