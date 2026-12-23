use super::*;
use teleaf_core::{InputMode, QUICK_REACTIONS, parity::ReactionChoice};

pub fn batch_bar(b: Bridge, selecting: Signal<bool>) -> View {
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
                .child(action(b, "复制", Action::MultiCopy))
                .child(
                    btn_primary("转发", move || b.action(Action::MultiForward))
                        .test_id("batch-forward"),
                )
                .child(
                    btn_danger("删除", move || b.action(Action::MultiDelete))
                        .test_id("batch-delete"),
                )
                .child(button("清除", move || {
                    selecting.set(false);
                    b.action(Action::MultiClear);
                })),
        )
}
fn prompt(b: Bridge) -> AnyElement {
    dynamic(move || b.read(D::OVERLAY, |s| s.batch_prompt().map(note))).into_element()
}
fn targets<'a>(s: &'a teleaf_core::CoreState, q: &'a str) -> impl Iterator<Item = i64> + 'a {
    s.store.chat_ids().filter(move |id| {
        q.is_empty()
            || s.store.chat(*id).is_some_and(|c| {
                c.title.to_lowercase().contains(q) || c.username.to_lowercase().contains(q)
            })
    })
}
pub fn forward(b: Bridge) -> View {
    let query = signal(String::new());
    let target = signal(None::<i64>);
    view()
        .flex_1()
        .gap_2()
        .test_id("forward")
        .child(
            field("查找目标会话")
                .auto_focus(true)
                .max_length(128)
                .test_id("forward-query")
                .on_change(move |v: &str| query.set(v.trim().to_lowercase()))
                .on_submit(move |_: &str| {
                    let chosen = target
                        .get_untracked()
                        .or_else(|| b.read(D::CHAT_LIST, |s| query.with(|q| targets(s, q).next())));
                    if let Some(id) = chosen
                        && !b.read(D::OVERLAY, |s| s.batch_checking())
                    {
                        b.dispatch(Cmd::ConfirmForwardTo(id));
                    }
                }),
        )
        .child(prompt(b))
        .child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                let mut opts = row()
                    .flex_wrap()
                    .child(chip("作为副本", s.forward.copy, move || {
                        b.action(Action::ForwardCopy)
                    }))
                    .child(chip("移除说明", s.forward.strip, move || {
                        b.action(Action::ForwardStrip)
                    }));
                if !s.forward_many {
                    opts = opts.child(button("转至收藏夹", move || {
                        batch(|| {
                            b.action(Action::Cancel);
                            b.action(Action::SaveMessage);
                        })
                    }));
                }
                if s.forward.album {
                    opts = opts.child(note(format!("整个相册 · {} 项", s.multi_select.len())));
                } else if !s.forward_many && s.selected_album().is_some() {
                    opts = opts.child(action(b, "转发整个相册", Action::AlbumForward));
                }
                opts
            })
        }))
        .child(
            list(
                move || b.read(D::CHAT_LIST, |s| query.with(|q| targets(s, q).count())),
                move |at| {
                    dynamic(move || {
                        let index = at.index();
                        let id =
                            b.read(D::CHAT_LIST, |s| query.with(|q| targets(s, q).nth(index)))?;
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
                                    .on_press(move || target.set(Some(id)))
                                    .child(avatar::chat(b, &s.store, c, 34., bg))
                                    .child(
                                        text(c.title.clone())
                                            .flex_1()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .truncate(),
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
            .estimated_item_size(px(52.)),
        )
        .child(
            row()
                .flex_wrap()
                .justify_end()
                .child(cancel(b))
                .child(dynamic(move || {
                    let id = target.get()?;
                    let title =
                        b.read(D::CHAT_LIST, |s| s.store.chat(id).map(|c| c.title.clone()))?;
                    if b.read(D::OVERLAY, |s| s.batch_checking()) {
                        return None;
                    }
                    Some(
                        btn_primary(format!("确认转发至 {title}"), move || {
                            b.dispatch(Cmd::ConfirmForwardTo(id));
                        })
                        .test_id("forward-confirm"),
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
                            chip("为所有人删除", s.delete_revoke, move || {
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
                let mut grid = row().flex_wrap();
                for glyph in QUICK_REACTIONS {
                    grid = grid.child(button(glyph, move || {
                        batch(|| {
                            b.dispatch(Cmd::ToggleReaction {
                                message_id,
                                emoji: glyph.into(),
                            });
                            b.action(Action::Cancel);
                        })
                    }));
                }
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
                            .unwrap_or_else(|| format!("✦ {id}")),
                    };
                    grid = grid.child(action(b, &label, Action::QuickReact(i)));
                }
                Some(grid)
            })
        })));
    overlays::sheet(b, "表情回应", panel, move || b.action(Action::Cancel))
}
