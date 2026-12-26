use super::*;
use teleaf_core::{InputMode, QUICK_REACTIONS, parity::ReactionChoice};

pub fn batch_bar(b: Bridge, selecting: Signal<bool>) -> View {
    let empty = computed(move || b.read(D::TIMELINE | D::OVERLAY, |s| s.multi_select.is_empty()));
    row()
        .px_4()
        .py_2()
        .border_t_1()
        .border_t_color(DIVIDER)
        .bg(PANEL)
        .justify_center()
        .test_id("batch")
        .child(
            row()
                .w_full()
                .max_w(px(760.))
                .flex_wrap()
                .gap_2()
                .child(
                    view().px_3().py_1().rounded_full().bg(ACTIVE).child(
                        text(move || {
                            b.read(D::TIMELINE | D::OVERLAY, |s| {
                                format!("已选 {}", s.multi_select.len())
                            })
                        })
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ACCENT),
                    ),
                )
                .child(view().flex_1())
                .child(
                    action(b, "复制", Action::MultiCopy)
                        .disabled(move || empty.get())
                        .disabled_style(|s| s.opacity(0.45)),
                )
                .child(
                    btn_primary("转发", move || b.action(Action::MultiForward))
                        .test_id("batch-forward")
                        .disabled(move || empty.get())
                        .disabled_style(|s| s.opacity(0.45)),
                )
                .child(
                    btn_danger("删除", move || b.action(Action::MultiDelete))
                        .test_id("batch-delete")
                        .disabled(move || empty.get())
                        .disabled_style(|s| s.opacity(0.45)),
                )
                .child(button("清除", move || {
                    selecting.set(false);
                    b.action(Action::MultiClear);
                })),
        )
}
fn prompt(b: Bridge) -> AnyElement {
    dynamic(move || {
        b.read(D::OVERLAY, |s| {
            // The core exposes permission counts only through this status. Keep
            // all of them, but let the native button own the confirmation.
            let status = s.batch_prompt()?;
            Some(note(status.strip_suffix(" · 确认转发").unwrap_or(&status)))
        })
    })
    .into_element()
}

fn recipient_detail(c: &teleaf_core::store::Chat) -> String {
    if c.username.is_empty() {
        format!("会话 ID：{}", c.id)
    } else {
        format!("@{}", c.username.trim_start_matches('@'))
    }
}

pub fn forward(b: Bridge) -> View {
    let query = signal(String::new());
    let target = signal(None::<i64>);
    let ids = computed(move || {
        let q = query.get();
        let user = q.trim_start_matches('@');
        b.read(D::CHAT_LIST, |s| {
            s.store
                .chat_ids()
                .filter(|id| {
                    q.is_empty()
                        || s.store.chat(*id).is_some_and(|c| {
                            c.title.to_lowercase().contains(&q)
                                || (!user.is_empty() && c.username.to_lowercase().contains(user))
                        })
                })
                .collect::<Vec<_>>()
        })
    });
    let recipient = computed(move || target.get().filter(|id| ids.with(|ids| ids.contains(id))));
    let confirm = move |id, open| {
        if recipient.get_untracked() == Some(id) && !b.read(D::default(), |s| s.batch_checking()) {
            b.dispatch(if open {
                Cmd::ForwardAndOpen(id)
            } else {
                Cmd::ConfirmForwardTo(id)
            });
        }
    };
    let list_ref = element_ref();
    let ime = use_context::<Ime>();
    let key_opts = || KeyOptions {
        when: nsh_core::keymap::When::Always,
        ..Default::default()
    };
    for (key, step) in [("up", -1isize), ("down", 1)] {
        on_key_with(key, key_opts(), move |_| {
            if ime.is_some_and(|ime| ime.0.get_untracked()) {
                return;
            }
            ids.with(|ids| {
                if ids.is_empty() {
                    return;
                }
                let next = target
                    .get_untracked()
                    .and_then(|cur| ids.iter().position(|&id| id == cur))
                    .map_or_else(
                        || if step > 0 { 0 } else { ids.len() - 1 },
                        |i| i.saturating_add_signed(step).min(ids.len() - 1),
                    );
                target.set(Some(ids[next]));
                list_ref.scroll_to_index(next as u32, percentage(0.5), px(0.), false);
            });
        });
    }
    view()
        .flex_1()
        .gap_2()
        .test_id("forward")
        .child(
            field("查找目标会话")
                .auto_focus(true)
                .max_length(128)
                .test_id("forward-query")
                .on_change(move |v: &str| {
                    target.set(None);
                    query.set(v.trim().to_lowercase())
                })
                .on_submit(move |_: &str| {
                    if ime.is_some_and(|ime| ime.0.get_untracked()) {
                        return;
                    }
                    if let Some(id) = recipient.get_untracked() {
                        confirm(id, false);
                    } else if let Some(first) = ids.with(|ids| ids.first().copied()) {
                        // Enter may choose the first result, but must never send unseen.
                        target.set(Some(first));
                        list_ref.scroll_to_index(0, percentage(0.), px(0.), false);
                    }
                }),
        )
        .child(prompt(b))
        .child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                let mut opts = row()
                    .flex_wrap()
                    .child(
                        toggle_switch("作为副本", s.forward.copy, move || {
                            b.action(Action::ForwardCopy)
                        })
                        .test_id("forward-copy"),
                    )
                    .child(
                        toggle_switch("移除说明", s.forward.strip, move || {
                            b.action(Action::ForwardStrip)
                        })
                        .test_id("forward-strip"),
                    );
                if !s.forward_many {
                    opts = opts.child(button("收藏原消息", move || {
                        batch(|| {
                            b.action(Action::Cancel);
                            b.action(Action::SaveMessage);
                        })
                    }));
                }
                if s.forward.album {
                    opts = opts.child(note(format!("整个相册（{} 项）", s.multi_select.len())));
                } else if !s.forward_many && s.selected_album().is_some() {
                    opts = opts.child(action(b, "转发整个相册", Action::AlbumForward));
                }
                opts
            })
        }))
        .child(
            list(
                move || ids.with(Vec::len),
                move |at| {
                    dynamic(move || {
                        let index = at.index();
                        let id = ids.with(|ids| ids.get(index).copied())?;
                        b.read(D::CHAT_LIST, |s| {
                            let c = s.store.chat(id)?;
                            let selected = target.get() == Some(id);
                            let bg = if selected { ACTIVE } else { FIELD };
                            Some(
                                row()
                                    .px_3()
                                    .py_2()
                                    .my(px(2.))
                                    .gap_3()
                                    .rounded_xl()
                                    .bg(bg)
                                    .hover(|s| s.bg(SURFACE_HOVER))
                                    .test_id(&format!("target-{id}"))
                                    .role(AccessibilityRole::Button)
                                    .accessibility_state(move || nsh_core::AccessibilityState {
                                        selected,
                                        ..Default::default()
                                    })
                                    .on_press(move || target.set(Some(id)))
                                    .child(avatar::chat(b, &s.store, c, 34., bg))
                                    .child(
                                        view()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .child(
                                                text(c.title.clone())
                                                    .text_size(px(14.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .truncate(),
                                            )
                                            .child(note(recipient_detail(c)).truncate()),
                                    )
                                    .child(when(
                                        move || selected,
                                        || icon_sized(Icon::Check, 16., ACCENT),
                                    )),
                            )
                        })
                    })
                },
            )
            .flex_1()
            .element_ref(&list_ref)
            .estimated_item_size(px(56.))
            .empty(note("没有匹配的会话").py_4().self_center()),
        )
        .child(dynamic(move || {
            let id = recipient.get()?;
            b.read(D::CHAT_LIST, |s| {
                let c = s.store.chat(id)?;
                Some(
                    row()
                        .test_id(&format!("recipient-{id}"))
                        .child(icon_sized(Icon::Forward, 16., ACCENT))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    scroll()
                                        .max_h(px(56.))
                                        .child(heading(&c.title).text_size(px(14.))),
                                )
                                .child(note(recipient_detail(c))),
                        ),
                )
            })
        }))
        .child(
            row()
                .flex_wrap()
                .justify_end()
                .child(cancel(b))
                .child(dynamic(move || {
                    let id = recipient.get()?;
                    if b.read(D::OVERLAY, |s| s.batch_checking()) {
                        return None;
                    }
                    Some(
                        row()
                            .gap_1()
                            .flex_wrap()
                            .child(
                                button("转发并前往", move || confirm(id, true))
                                    .test_id("forward-open"),
                            )
                            .child(
                                btn_primary("确认转发", move || confirm(id, false))
                                    .test_id("forward-confirm"),
                            ),
                    )
                })),
        )
}
pub fn delete(b: Bridge) -> View {
    view()
        .flex_1()
        .gap_3()
        .test_id("delete-confirm")
        .child(prompt(b))
        .child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                let mut body = view().gap_3();
                if !s.batch_checking() {
                    if s.can_toggle_revoke() {
                        body = body.child(
                            toggle_switch("为所有人删除", s.delete_revoke, move || {
                                b.dispatch(Cmd::ToggleDeleteRevoke)
                            })
                            .test_id("revoke"),
                        );
                    } else {
                        body = body.child(note(if s.delete_revoke {
                            "按权限为所有人删除"
                        } else {
                            "仅为自己删除"
                        }));
                    }
                    body = body.child(btn_danger("确认删除", move || {
                        b.action(Action::Confirm)
                    }));
                }
                body.child(cancel(b))
            })
        }))
}
fn reaction_tile(label: String, click: impl Fn() + 'static) -> View {
    view()
        .w(px(46.))
        .h(px(46.))
        .rounded_xl()
        .bg(FIELD)
        .hover(|s| s.bg(ACTIVE))
        .active(|s| s.opacity(0.75))
        .items_center()
        .justify_center()
        .on_press(click)
        .child(text(label).text_size(px(22.)))
}

pub fn reactions(b: Bridge) -> Dialog {
    let panel = view()
        .flex_1()
        .gap_2()
        .test_id("reactions")
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::COMPOSER | D::OVERLAY | D::TIMELINE, |s| {
                let InputMode::React(message_id) = s.input_mode else {
                    return None;
                };
                let mut quick = row().flex_wrap().gap_2();
                for glyph in QUICK_REACTIONS {
                    quick = quick.child(reaction_tile(glyph.into(), move || {
                        batch(|| {
                            b.dispatch(Cmd::ToggleReaction {
                                message_id,
                                emoji: glyph.into(),
                            });
                            b.action(Action::Cancel);
                        })
                    }));
                }
                let mut more = row().flex_wrap().gap_2();
                let mut has_more = false;
                for (i, r) in s.reaction_choices().iter().enumerate() {
                    let label = match r {
                        ReactionChoice::Emoji(glyph)
                            if QUICK_REACTIONS.contains(&glyph.as_str()) =>
                        {
                            continue;
                        }
                        ReactionChoice::Emoji(glyph) => glyph.clone(),
                        ReactionChoice::Custom(id) => s
                            .store
                            .custom_emoji(*id)
                            .map(str::to_owned)
                            .unwrap_or_else(|| "✦".into()),
                    };
                    has_more = true;
                    more = more.child(reaction_tile(label, move || {
                        b.action(Action::QuickReact(i))
                    }));
                }
                let mut body = view().gap_3().child(note("常用回应")).child(quick);
                if has_more {
                    body = body.child(note("更多可用回应")).child(more);
                }
                Some(body)
            })
        })));
    overlays::sheet(b, "表情回应", panel, move || b.action(Action::Cancel))
}
