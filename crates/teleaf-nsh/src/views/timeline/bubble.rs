use super::*;
use super::{media::card, poll::poll, rich::rich_text};
use teleaf_core::store::{ChatPeer, Detail};

fn joins(a: &Message, b: &Message) -> bool {
    a.outgoing == b.outgoing
        && (a.outgoing || a.sender.is_some() && a.sender == b.sender)
        && !a.info.is_service
        && !b.info.is_service
        && a.info.timestamp.abs_diff(b.info.timestamp) <= 180
        && a.info
            .stamp
            .zip(b.info.stamp)
            .is_some_and(|(x, y)| x.same_date(y))
}

fn center_pill(label: impl Into<String>) -> View {
    view()
        .my_1()
        .px_3()
        .py_1()
        .rounded_full()
        .bg(PILL_BG)
        .self_center()
        .child(
            text(label.into())
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(PILL_INK),
        )
}

pub(super) fn message(
    b: Bridge,
    s: &CoreState,
    (index, end): (usize, usize),
    row_index: usize,
    range: Memo<Range>,
    selecting: bool,
    hovered: Signal<Option<i64>>,
) -> Option<View> {
    let touch = use_context::<DesktopWindow>().is_none() && window().width.0 < COMPACT;
    let messages = &s.store.messages;
    let m = messages.get(index)?;
    let id = m.id;
    let extras = m.info.extras();
    let chat = s.store.active_chat.and_then(|id| s.store.chat(id));
    let group = !m.outgoing
        && chat.is_some_and(|c| !c.is_channel && !matches!(c.peer, Some(ChatPeer::Private(_))));
    let first = index == 0 || !joins(&messages[index - 1], m);
    let last = messages
        .get(end)
        .is_none_or(|next| !joins(&messages[end - 1], next));

    let mut outer = view()
        .px_3()
        .pt(px(if first { 7. } else { 2. }))
        .pb(px(if end == messages.len() { 12. } else { 0. }))
        .test_id(&format!("message-{id}"));

    if let Some(date) = m.info.stamp
        && (index == 0
            || messages[index - 1]
                .info
                .stamp
                .is_none_or(|d| !date.same_date(d)))
    {
        let today = teleaf_core::calendar::local(teleaf_core::store::unix_now());
        let label = match today {
            Some(d) if d.same_date(date) => "今天".into(),
            Some(d) if d.year == date.year => format!("{}月{}日", date.month, date.day),
            _ => format!("{}年{}月{}日", date.year, date.month, date.day),
        };
        outer = outer.child(center_pill(label));
    }
    if m.info.is_service {
        return Some(outer.child(center_pill(&m.text)));
    }
    if let Some(c) = chat
        && c.unread > 0
        && !m.outgoing
        && id > c.read_inbox
        && !messages[..index]
            .iter()
            .rev()
            .take_while(|p| p.id > c.read_inbox)
            .any(|p| !p.outgoing)
    {
        outer = outer.child(
            view()
                .my_2()
                .py_1()
                .px_3()
                .self_center()
                .rounded_full()
                .bg(ACTIVE)
                .child(
                    text(format!("{} 条未读消息", c.unread))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ACCENT),
                ),
        );
    }

    let sticker = m
        .media
        .as_ref()
        .is_some_and(|med| med.kind == MediaKind::Sticker);
    let has_photo = !sticker
        && m.media
            .as_ref()
            .is_some_and(|med| med.kind.is_inline_image());
    let is_selected = !selecting && s.selected_message == Some(id);
    let highlight_query = if s.show_search {
        s.search_query.as_str()
    } else {
        ""
    };

    let mut bubble = view().max_w(px(480.)).gap(px(3.)).flex_shrink(1.);
    if sticker {
        bubble = bubble.py_1();
    } else {
        let bg = if is_selected {
            if m.outgoing {
                SELECTED_BUBBLE_OUT
            } else {
                SELECTED_BUBBLE_IN
            }
        } else if m.outgoing {
            BUBBLE_OUT
        } else {
            BUBBLE_IN
        };
        bubble = bubble
            .px(px(if has_photo { 4. } else { 11. }))
            .py(px(if has_photo { 4. } else { 6. }))
            .rounded(px(14.))
            .bg(bg)
            .border_1()
            .border_color(if is_selected {
                SELECTED_RING
            } else if m.outgoing {
                BUBBLE_OUT_BORDER
            } else {
                BUBBLE_IN_BORDER
            })
            .shadow_2xs();
        // Flatten only the sender-facing edge between consecutive messages.
        if !first {
            bubble = if m.outgoing {
                bubble.rounded_tr(px(5.))
            } else {
                bubble.rounded_tl(px(5.))
            };
        }
        let end_radius = px(if last { 3. } else { 5. });
        bubble = if m.outgoing {
            bubble.rounded_br(end_radius)
        } else {
            bubble.rounded_bl(end_radius)
        };
    }

    let text_pad = if has_photo { 6. } else { 0. };
    let peer = avatar::peer(m.sender);
    if group && first && !sticker {
        bubble = bubble.child(
            text(s.store.sender_label(m))
                .px(px(text_pad))
                .text_size(px(12.5))
                .test_id(&format!("author-{id}"))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(PEER_INK[peer.unsigned_abs() as usize % 7]),
        );
    }

    let menu_at = use_context::<message_menu::MenuPoint>().unwrap().0;
    // Selectable text owns its native edit menu. Listen directly on it
    // as well as on the surrounding bubble so both hits open the same menu.
    let context_menu = move |message| {
        move |e: &nsh_core::element::ContextMenuEvent| {
            menu_at.set(Some(e.page_position));
            select(b, message, Action::Menu)
        }
    };
    let selectable = move |rt: Text, message| {
        if selecting {
            rt
        } else {
            rt.selectable(true)
                .test_id(&format!("body-{message}"))
                .on_context_menu(context_menu(message))
        }
    };
    bubble = bubble.test_id(&format!("bubble-{id}"));
    if !selecting {
        bubble = bubble
            .on_press(move |e: &PressEvent| {
                if touch {
                    select(b, id, Action::Menu)
                } else if e.clicks == 2 {
                    b.dispatch(Cmd::SetInputMode(InputMode::Reply(id)))
                } else {
                    b.dispatch(Cmd::SelectMessage(Some(id)))
                }
            })
            .on_context_menu(context_menu(id))
            .on_long_press(move || select(b, id, Action::Menu));
    }

    if let Some(origin) = &extras.forwarded_from {
        bubble = bubble.child(
            note(format!("转发自 {}", s.store.forward_label(origin)))
                .px(px(text_pad))
                .text_color(ACCENT),
        );
    }

    if let Some(reply) = &extras.reply {
        let target = reply.message_id;
        let same_chat = reply.chat_id == 0 || Some(reply.chat_id) == s.store.active_chat;
        let snippet = if reply.excerpt.is_empty() {
            messages
                .iter()
                .find(|msg| msg.id == target)
                .and_then(|msg| super::rich::clean_body(msg).map(|(t, _)| t))
                .map(|t| t.chars().take(100).collect())
                .unwrap_or_else(|| format!("#{target}"))
        } else {
            reply.excerpt.clone()
        };
        bubble = bubble.child(
            view()
                .mx(px(text_pad))
                .border_l(px(3.))
                .border_l_color(ACCENT)
                .bg(SURFACE_ACTIVE)
                .px_2()
                .py_1()
                .rounded_md()
                .child(
                    text(
                        messages
                            .iter()
                            .find(|msg| msg.id == target)
                            .map(|msg| s.store.sender_label(msg))
                            .unwrap_or_else(|| "引用".into()),
                    )
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ACCENT),
                )
                .child(note(snippet).truncate().text_color(INK))
                .on_press(move || {
                    if same_chat {
                        b.dispatch(Cmd::SelectMessage(Some(id)));
                        b.dispatch(Cmd::JumpToQuote);
                    } else {
                        b.error.set(Some("引用来自其他会话".into()));
                    }
                }),
        );
    }

    let mut caption = rich_text(b, m, s.revealed_spoilers.contains(&id), highlight_query)
        .map(|rt| view().px(px(text_pad)).child(selectable(rt, id)));

    if let Some(detail) = extras.detail.as_deref()
        && let Some(rich_card) = detail_card(b, id, detail, m.outgoing)
    {
        bubble = bubble.child(rich_card);
    }

    if m.info.caption_above
        && let Some(cap) = caption.take()
    {
        bubble = bubble.child(cap);
    }

    if end > index + 1 {
        let mut grid = view().gap(px(3.)).test_id(&format!("album-{id}"));
        for pair in messages[index..end].chunks(2) {
            let mut line = row().gap(px(3.));
            for member in pair {
                let mut tile = view().gap(px(2.));
                if !selecting {
                    tile = tile.on_context_menu(context_menu(member.id));
                }
                if let Some(media) = &member.media {
                    tile = tile.child(card(b, s, member, media, row_index, range, true));
                }
                if member.id != id
                    && let Some(rt) = rich_text(
                        b,
                        member,
                        s.revealed_spoilers.contains(&member.id),
                        highlight_query,
                    )
                {
                    tile = tile.child(view().px_1().child(selectable(rt, member.id)));
                }
                if selecting && member.id != id {
                    tile = tile.child(check(b, s, member.id));
                }
                line = line.child(tile);
            }
            grid = grid.child(line);
        }
        bubble = bubble.child(grid);
    } else if let Some(media) = &m.media {
        bubble = bubble.child(card(b, s, m, media, row_index, range, false));
    }

    // Let plain messages share their last row with the timestamp when it fits.
    // Keep cards, reactions and multi-line text in their original reading order.
    let inline_time = m.media.is_none()
        && !m.text.contains('\n')
        && !m.info.caption_above
        && extras.link_preview.is_none()
        && !m.info.can_get_thread
        && extras.reactions.is_empty()
        && !matches!(m.info.sending, Sending::Failed { .. })
        && (m.info.stamp.is_some() || m.outgoing);
    if !inline_time
        && !m.info.caption_above
        && let Some(cap) = caption.take()
    {
        bubble = bubble.child(cap);
    }

    if let Some(lp) = &extras.link_preview {
        let mut link = view()
            .mx(px(text_pad))
            .border_l(px(3.))
            .border_l_color(ACCENT)
            .bg(FIELD)
            .px_3()
            .py_2()
            .rounded_lg()
            .gap(px(2.))
            .child(
                text(lp.site_name.clone())
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ACCENT),
            )
            .child(heading(&lp.title).text_size(px(13.5)))
            .child(note(&lp.description))
            .on_press(move || select(b, id, Action::OpenMessageLink));
        if lp.has_instant_view() {
            let url = lp.url.clone();
            link = link.child(
                btn_primary("⚡ 即时阅读", move || {
                    b.dispatch(Cmd::OpenInstantView(url.clone()))
                })
                .mt_1(),
            );
        }
        bubble = bubble.child(link);
    }

    if let Some(p) = m.poll() {
        bubble = bubble.child(poll(b, id, p));
    }
    if m.info.can_get_thread && s.active_thread.is_none() {
        bubble = bubble.child(
            button(
                format!("💬 {} 条评论", m.info.reply_count),
                move || b.dispatch(Cmd::OpenCommentThread(id)),
            )
            .test_id(&format!("comments-{id}")),
        );
    }
    if let Sending::Failed { reason, can_retry } = &m.info.sending {
        bubble = bubble.child(
            note(format!("发送失败 · {reason}"))
                .px(px(text_pad))
                .text_color(DANGER),
        );
        if *can_retry {
            bubble = bubble.child(btn_danger("重试发送", move || {
                b.dispatch(Cmd::RetryMessage(id))
            }));
        }
    }
    if !extras.reactions.is_empty() {
        bubble = bubble.child(row().px(px(text_pad)).flex_wrap().gap_1().children(
            extras.reactions.iter().enumerate().map(|(index, r)| {
                let emoji = r
                    .custom_emoji_id
                    .and_then(|i| s.store.custom_emoji(i))
                    .unwrap_or(&r.emoji)
                    .to_owned();
                let title = format!("{} {}{}", emoji, r.count, if r.chosen { " ✓" } else { "" });
                view()
                    .px_2()
                    .py(px(3.))
                    .rounded_full()
                    .bg(if r.chosen { BRAND } else { FIELD })
                    .hover(|s| s.opacity(0.85))
                    .on_press(move || {
                        b.dispatch(Cmd::ToggleMessageReaction {
                            message_id: id,
                            index,
                        })
                    })
                    .child(
                        text(title)
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if r.chosen { ON_BRAND } else { INK }),
                    )
            }),
        ));
    }

    // Bottom-right compact metadata row (views + edited + timestamp + vector checkmark).
    let meta_color = if sticker {
        PILL_INK
    } else if m.outgoing {
        BUBBLE_OUT_META
    } else {
        MUTED
    };
    let mut meta_parts = Vec::new();
    if extras.view_count > 0 {
        meta_parts.push(format!("{} 次浏览", extras.view_count));
    }
    if extras.forward_count > 0 {
        meta_parts.push(format!("↗ {}", extras.forward_count));
    }
    if m.info.pinned {
        meta_parts.push("已置顶".into());
    }
    if m.info.edited {
        meta_parts.push("已编辑".into());
    }
    if let Some(stamp) = m.info.stamp {
        meta_parts.push(stamp.time());
    }
    let read_outbox = chat.map_or(0, |c| c.read_outbox);
    let has_receipt = m.outgoing;
    if !meta_parts.is_empty() || has_receipt {
        let mut meta_row = row().gap_1().items_center().self_end();
        if !meta_parts.is_empty() {
            meta_row = meta_row.child(
                text(meta_parts.join(" · "))
                    .text_size(px(11.))
                    .text_color(meta_color),
            );
        }
        if m.outgoing {
            match &m.info.sending {
                Sending::Pending => {
                    meta_row = meta_row.child(text("…").text_size(px(11.)).text_color(meta_color));
                }
                Sending::Failed { .. } => {
                    meta_row = meta_row.child(text("!").text_size(px(11.)).text_color(DANGER));
                }
                Sending::Sent => {
                    let glyph = if id <= read_outbox {
                        Icon::Read
                    } else {
                        Icon::Check
                    };
                    meta_row = meta_row.child(icon_sized(glyph, 13., meta_color));
                }
            }
        }
        if sticker {
            meta_row = meta_row.px_2().py(px(2.)).rounded_full().bg(PILL_BG);
        } else if has_photo {
            meta_row = meta_row.px(px(text_pad));
        }
        bubble = if let Some(cap) = caption {
            bubble.child(
                row()
                    .items_end()
                    .flex_wrap()
                    .gap_y(px(1.))
                    .child(cap.min_w(px(0.)).flex_shrink(1.))
                    .child(meta_row.flex_grow(1.).justify_end()),
            )
        } else {
            bubble.child(meta_row)
        };
    }

    let mut line = row().items_end().gap_2();
    if selecting {
        line = line.child(check(b, s, id));
    }
    if group {
        line = line.child(if last {
            avatar::face(
                b,
                peer,
                &s.store.sender_label(m),
                m.sender
                    .and_then(|sender| s.store.sender_avatar(sender))
                    .map(|a| a.file_id),
                32.,
            )
        } else {
            view().w(px(32.)).flex_none()
        });
    }
    if m.outgoing {
        line = line.justify_end();
    }

    let mut column = view()
        .max_w(percentage(if touch { 0.86 } else { 0.76 }))
        .flex_shrink(1.)
        .gap(px(3.))
        .child(bubble);
    if !extras.inline_keyboard.is_empty() {
        column = column.child(view().gap_1().test_id(&format!("bot-{id}")).children(
            extras.inline_keyboard.iter().enumerate().map(|(r, keys)| {
                row()
                    .gap_1()
                    .children(keys.iter().enumerate().map(|(col, key)| {
                        view()
                            .flex_1()
                            .py_2()
                            .px_3()
                            .rounded_xl()
                            .bg(PANEL)
                            .border_1()
                            .border_color(DIVIDER)
                            .shadow_2xs()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(SURFACE_HOVER))
                            .test_id(&format!("inline-{id}-{r}-{col}"))
                            .on_press(move || {
                                b.dispatch(Cmd::TriggerInlineButton {
                                    message_id: id,
                                    row: r,
                                    col,
                                })
                            })
                            .child(
                                text(key.text.clone())
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ACCENT)
                                    .truncate(),
                            )
                    }))
            }),
        ));
    }

    let outgoing = m.outgoing;
    let repeatable = matches!(m.info.sending, Sending::Sent) && id != 0;
    let hover_pill = move || {
        // The zero-basis slot gets only the space left after bubble layout.
        // Mounting the buttons must never reflow text or move the scroll anchor.
        let space = signal(0u8);
        let pill = row()
            .absolute()
            .bottom(px(0.))
            .bg(PANEL)
            .border_1()
            .border_color(DIVIDER)
            .rounded_full()
            .px_1()
            .gap(px(0.))
            .shadow_xs()
            .child(when(
                move || space.get() >= 3,
                move || {
                    icon_btn(Icon::Reply, "回复", move || {
                        b.dispatch(Cmd::SetInputMode(InputMode::Reply(id)))
                    })
                    .test_id(&format!("reply-{id}"))
                },
            ))
            .child(when(
                move || space.get() >= 4 || (!repeatable && space.get() >= 2),
                move || {
                    icon_btn(Icon::Smile, "回应", move || {
                        b.dispatch(Cmd::ToggleReaction {
                            message_id: id,
                            emoji: "❤️".into(),
                        })
                    })
                    .test_id(&format!("react-{id}"))
                },
            ))
            .child(when(
                move || {
                    repeatable
                        && space.get() >= 2
                        && b.read(D::OVERLAY, |s| {
                            s.selected_message != Some(id)
                                || teleaf_core::menu::permissions(s).is_none_or(|p| p.copy)
                        })
                },
                move || {
                    view()
                        .w(px(32.))
                        .h(px(32.))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(ACTIVE))
                        .tooltip(note("复读到当前会话").bg(PANEL).p_1().rounded_md())
                        .test_id(&format!("repeat-{id}"))
                        .on_press(move || b.dispatch(Cmd::RepeatMessage(id)))
                        .child(
                            text("+1")
                                .text_color(ACCENT)
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                },
            ))
            .child(
                icon_btn(Icon::More, "更多", move || select(b, id, Action::Menu))
                    .on_mouse_enter(move |e: &MouseEvent| menu_at.set(Some(e.page_position)))
                    .test_id(&format!("menu-{id}")),
            );
        view()
            .flex_1()
            .min_w(px(0.))
            .h(px(0.))
            .on_layout(move |rect: &Bounds<Points>| {
                space.set(((rect.size.width.0 - 10.) / 32.) as u8)
            })
            .child(if outgoing {
                pill.right(px(0.))
            } else {
                pill.left(px(0.))
            })
    };

    if !selecting && !touch {
        line = line
            .on_mouse_enter(move |_: &nsh_core::element::MouseEvent| hovered.set(Some(id)))
            .on_mouse_leave(move |_: &nsh_core::element::MouseEvent| {
                if hovered.get_untracked() == Some(id) {
                    hovered.set(None)
                }
            });
        if m.outgoing {
            line = line
                .child(when(move || hovered.get() == Some(id), hover_pill))
                .child(column);
        } else {
            line = line
                .child(column)
                .child(when(move || hovered.get() == Some(id), hover_pill));
        }
        return Some(outer.child(line));
    }

    Some(outer.child(line.child(column)))
}

fn check(b: Bridge, s: &CoreState, id: i64) -> View {
    let on = s.multi_select.contains(&id);
    view()
        .w(px(24.))
        .h(px(24.))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(if on { BRAND } else { MUTED })
        .items_center()
        .justify_center()
        .bg(if on { BRAND } else { PANEL })
        .test_id(&format!("select-{id}"))
        .on_press(move || b.dispatch(Cmd::ToggleSelection(id)))
        .child(when(move || on, || icon_sized(Icon::Check, 13., ON_BRAND)))
}

pub(super) fn select(b: Bridge, id: i64, action: Action) {
    batch(|| {
        b.dispatch(Cmd::SelectMessage(Some(id)));
        b.action(action);
    })
}

fn detail_card(b: Bridge, id: i64, detail: &Detail, outgoing: bool) -> Option<View> {
    match detail {
        Detail::Location {
            lat,
            lon,
            title,
            address,
        } => {
            let heading_text = if title.is_empty() {
                "位置分享".to_owned()
            } else {
                title.clone()
            };
            let sub = if address.is_empty() {
                format!("{lat:.5}, {lon:.5}")
            } else {
                format!("{address} · {lat:.4}, {lon:.4}")
            };
            Some(
                row()
                    .min_w(px(220.))
                    .p_2()
                    .gap_3()
                    .rounded_xl()
                    .bg(FIELD)
                    .hover(|s| s.bg(SURFACE_HOVER))
                    .test_id(&format!("location-{id}"))
                    .on_press(move || select(b, id, Action::OpenMessageLink))
                    .child(
                        view()
                            .w(px(40.))
                            .h(px(40.))
                            .flex_none()
                            .rounded_full()
                            .bg(BRAND)
                            .items_center()
                            .justify_center()
                            .child(icon_sized(Icon::Location, 19., ON_BRAND)),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                text(heading_text)
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate(),
                            )
                            .child(note(sub).truncate()),
                    ),
            )
        }
        Detail::Contact { name, phone } => {
            let title = if name.is_empty() {
                "联系人".to_owned()
            } else {
                name.clone()
            };
            Some(
                row()
                    .min_w(px(210.))
                    .p_2()
                    .gap_3()
                    .rounded_xl()
                    .bg(FIELD)
                    .test_id(&format!("contact-{id}"))
                    .child(avatar::face(b, id, &title, None, 40.))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                text(title)
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate(),
                            )
                            .child(note(phone.clone()).truncate()),
                    ),
            )
        }
        Detail::Call { reason, duration } => {
            let missed = matches!(*reason, "未接" | "已拒绝");
            let title = if outgoing {
                "拨出语音通话"
            } else {
                "语音来电"
            };
            let sub = if !reason.is_empty() && *duration <= 0 {
                (*reason).to_owned()
            } else if !reason.is_empty() {
                format!("{reason} · {}:{:02}", duration / 60, duration % 60)
            } else {
                format!("通话时长 {}:{:02}", duration / 60, duration % 60)
            };
            Some(
                row()
                    .min_w(px(200.))
                    .p_2()
                    .gap_3()
                    .rounded_xl()
                    .bg(FIELD)
                    .test_id(&format!("call-{id}"))
                    .child(
                        view()
                            .w(px(38.))
                            .h(px(38.))
                            .flex_none()
                            .rounded_full()
                            .bg(if missed { SURFACE_ELEVATED } else { BRAND })
                            .items_center()
                            .justify_center()
                            .child(icon_sized(
                                Icon::Phone,
                                18.,
                                if missed { DANGER } else { ON_BRAND },
                            )),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                text(title)
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if missed { DANGER } else { INK }),
                            )
                            .child(note(sub)),
                    ),
            )
        }
        Detail::Dice { emoji, value } => Some(
            row()
                .px_3()
                .py_2()
                .gap_3()
                .rounded_xl()
                .bg(FIELD)
                .test_id(&format!("dice-{id}"))
                .child(text(emoji.clone()).text_size(px(28.)))
                .child(
                    view()
                        .gap(px(1.))
                        .child(
                            text(format!("点数 {value}"))
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(note("Telegram 随机投掷")),
                ),
        ),
        Detail::Service { .. } => None,
    }
}
