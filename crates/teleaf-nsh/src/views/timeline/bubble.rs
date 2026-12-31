use super::*;
use super::{media::card, poll::poll, rich::rich_text};
use teleaf_core::store::{ChatPeer, Detail, InlineButtonKind};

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

// Only a change to what this row displays should replace its native views.
// Paths and transfer progress have their own subscriptions in media::card.
#[derive(PartialEq)]
pub(super) struct RowContent {
    row_index: usize,
    members: Vec<Message>,
    first: bool,
    last: bool,
    date: bool,
    unread: Option<i64>,
    group: bool,
    sender: String,
    avatar: Option<i32>,
    forward: Option<String>,
    quote: Option<(String, String, bool)>,
    selected: bool,
    read: bool,
    show_thread: bool,
    selectable: Vec<i64>,
    search: String,
    revealed: Vec<i64>,
    revealed_media: Vec<i64>,
    checked: Vec<i64>,
    translation: Option<String>,
}

pub(super) fn snapshot(
    s: &CoreState,
    (index, end): (usize, usize),
    row_index: usize,
) -> Option<RowContent> {
    let messages = &s.store.messages;
    let mut members = messages.get(index..end)?.to_vec();
    for member in &mut members {
        if let Some(media) = &mut member.media {
            media.path = None;
            if let Some(detail) = &mut media.detail {
                detail.path = None;
            }
            if member.info.extras().media_meta.is_some() {
                let meta = member.info.extras_mut().media_meta.as_mut().unwrap();
                meta.downloaded_bytes = 0;
                meta.downloading = false;
            }
        }
        if !member.info.extras().reactions.is_empty() {
            for r in &mut member.info.extras_mut().reactions {
                if let Some(text) = r.custom_emoji_id.and_then(|i| s.store.custom_emoji(i)) {
                    r.emoji = text.to_owned();
                }
            }
        }
    }
    let m = members.first()?;
    let chat = s.store.active_chat.and_then(|id| s.store.chat(id));
    let group = !m.outgoing
        && chat.is_some_and(|c| !c.is_channel && !matches!(c.peer, Some(ChatPeer::Private(_))));
    let previous = index.checked_sub(1).and_then(|i| messages.get(i));
    let unread = chat
        .filter(|c| {
            c.unread > 0
                && !m.outgoing
                && m.id > c.read_inbox
                && !messages[..index]
                    .iter()
                    .rev()
                    .take_while(|p| p.id > c.read_inbox)
                    .any(|p| !p.outgoing)
        })
        .map(|c| c.unread);
    let quote = m.info.extras().reply.as_ref().map(|reply| {
        let target = messages.iter().find(|msg| msg.id == reply.message_id);
        let sender = target
            .map(|msg| s.store.sender_label(msg))
            .unwrap_or_else(|| "引用".into());
        let snippet = if reply.excerpt.is_empty() {
            target
                .and_then(|msg| rich::clean_body(msg).map(|(_, base)| msg.snippet(base, 100)))
                .unwrap_or_else(|| format!("#{}", reply.message_id))
        } else {
            reply.excerpt.clone()
        };
        (
            sender,
            snippet,
            reply.chat_id == 0 || Some(reply.chat_id) == s.store.active_chat,
        )
    });
    Some(RowContent {
        row_index,
        first: previous.is_none_or(|p| !joins(p, m)),
        last: messages
            .get(end)
            .is_none_or(|next| !joins(&messages[end - 1], next)),
        date: previous
            .and_then(|p| p.info.stamp)
            .zip(m.info.stamp)
            .is_none_or(|(a, b)| !a.same_date(b)),
        unread,
        group,
        sender: s.store.sender_label(m),
        avatar: m
            .sender
            .and_then(|sender| s.store.sender_avatar(sender))
            .map(|a| a.file_id),
        forward: m
            .info
            .extras()
            .forwarded_from
            .as_ref()
            .map(|o| s.store.forward_label(o)),
        quote,
        selected: members.iter().any(|m| s.selected_message == Some(m.id)),
        read: m.outgoing && m.id <= chat.map_or(0, |c| c.read_outbox),
        show_thread: m.info.can_get_thread && s.active_thread.is_none(),
        selectable: members
            .iter()
            .filter(|m| teleaf_core::menu::selectable(s, m))
            .map(|m| m.id)
            .collect(),
        search: if s.show_search {
            s.search_query.clone()
        } else {
            String::new()
        },
        revealed: members
            .iter()
            .map(|m| m.id)
            .filter(|id| s.revealed_spoilers.contains(id))
            .collect(),
        revealed_media: members
            .iter()
            .map(|m| m.id)
            .filter(|id| s.revealed_media.contains(id))
            .collect(),
        checked: members
            .iter()
            .map(|m| m.id)
            .filter(|id| s.multi_select.contains(id))
            .collect(),
        translation: s.security.translation_for(m.id).map(str::to_owned),
        members,
    })
}

// NSH needs a selectable *area* in addition to the individual rich runs.
// A row owns its selection, so recycling it or changing permissions drops
// both the range and its shortcut. Never fall back to copying a whole row.
fn text_region(b: Bridge, id: i64, enabled: bool, content: View) -> View {
    let region = view().child(content);
    if !enabled {
        return region;
    }
    let selected = signal(String::new());
    let chat = b.read(D::default(), |s| s.store.active_chat);
    effect(move || {
        if selected.with(|text| !text.is_empty()) {
            on_key("mod+c", move |_| {
                if b.read(D::default(), |s| {
                    s.store.active_chat == chat
                        && !s.has_overlay()
                        && s.multi_select.is_empty()
                        && s.store
                            .messages
                            .iter()
                            .any(|m| m.id == id && teleaf_core::menu::selectable(s, m))
                }) {
                    drop(nsh_core::element::set_clipboard_text(
                        selected.get_untracked(),
                    ));
                }
            });
        }
    });
    region.selectable(enabled).on_text_selection_change(
        move |e: &nsh_core::element::TextSelectionEvent| {
            if !e.dragging || e.text.is_empty() {
                selected.set(e.text.clone());
            }
        },
    )
}

pub(super) fn message(
    b: Bridge,
    data: &RowContent,
    range: Memo<Range>,
    selecting: bool,
    hovered: Signal<Option<i64>>,
) -> Option<View> {
    let touch = touch_compact(use_context::<DesktopWindow>().is_some());
    let m = data.members.first()?;
    let id = m.id;
    let extras = m.info.extras();
    let (first, last, group, row_index) = (data.first, data.last, data.group, data.row_index);
    let last_id = data.members.last()?.id;
    let mut outer = view()
        .px_3()
        .pt(px(if first { 7. } else { 2. }))
        .pb(move || {
            px(
                if b.read(D::TIMELINE, |s| {
                    s.store.messages.last().is_some_and(|m| m.id == last_id)
                }) {
                    12.
                } else {
                    0.
                },
            )
        })
        .test_id(&format!("message-{id}"));

    if let Some(date) = m.info.stamp
        && data.date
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
    if let Some(unread) = data.unread {
        outer = outer.child(
            view()
                .my_2()
                .py_1()
                .px_3()
                .self_center()
                .rounded_full()
                .bg(ACTIVE)
                .child(
                    text(format!("{unread} 条未读消息"))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ACCENT),
                ),
        );
    }

    let sticker = m
        .media
        .as_ref()
        .is_some_and(|med| media::is_sticker(m, med));
    let has_photo = !sticker
        && m.media.as_ref().is_some_and(|med| {
            med.kind.is_inline_image()
                || matches!(med.kind, MediaKind::Video | MediaKind::VideoNote)
        });
    let highlight = use_context::<MessageHighlight>();
    let is_selected = if selecting {
        data.checked.contains(&id)
    } else {
        data.selected
            && highlight.is_some_and(|h| match h.0.get() {
                HighlightMode::Keyboard => true,
                HighlightMode::Flash(target) => data.members.iter().any(|m| m.id == target),
                HighlightMode::Off => false,
            })
    };
    let highlight_query = data.search.as_str();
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
            text(data.sender.clone())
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
    let selectable = move |rt: Text, message, first: bool| {
        if selecting {
            rt
        } else {
            let rt = rt
                .selectable(data.selectable.contains(&message))
                .on_context_menu(context_menu(message));
            if first {
                rt.test_id(&format!("body-{message}"))
            } else {
                rt
            }
        }
    };
    bubble = bubble.test_id(&format!("bubble-{id}"));
    if !selecting {
        bubble = bubble
            .on_press(move |e: &PressEvent| {
                if let Some(h) = highlight {
                    h.0.set(HighlightMode::Off);
                }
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

    if let Some(origin) = &data.forward {
        let linked = extras.forward_target.is_some();
        let mut header = row().gap_1().px(px(text_pad)).child(
            note(format!("转发自 {origin}"))
                .flex_shrink(1.)
                .text_color(ACCENT),
        );
        if linked && !selecting {
            header = header
                .test_id(&format!("forward-origin-{id}"))
                .role(AccessibilityRole::Link)
                .accessibility_description("查看原消息")
                .child(icon_sized(Icon::External, 13., ACCENT))
                .on_press(move || b.dispatch(Cmd::OpenForwardOrigin(id)));
        }
        bubble = bubble.child(header);
    }

    if let Some((sender, snippet, same_chat)) = &data.quote {
        let same_chat = *same_chat;
        let mut quote_box = view()
            .mx(px(text_pad))
            .border_l(px(3.))
            .border_l_color(ACCENT)
            .bg(SURFACE_ACTIVE)
            .px_2()
            .py_1()
            .rounded_md()
            .child(
                text(sender.clone())
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ACCENT),
            )
            .child(note(snippet.clone()).truncate().text_color(INK));
        if !selecting {
            quote_box = quote_box.on_press(move || {
                if same_chat {
                    b.dispatch(Cmd::SelectMessage(Some(id)));
                    b.dispatch(Cmd::JumpToQuote);
                } else {
                    b.error.set(Some("引用来自其他会话".into()));
                }
            });
        }
        bubble = bubble.child(quote_box);
    }

    let mut caption = rich_text(
        b,
        m,
        data.revealed.contains(&id),
        highlight_query,
        selectable,
    )
    .map(|rt| {
        let region =
            text_region(b, id, !selecting && data.selectable.contains(&id), rt).px(px(text_pad));
        if selecting {
            region.pointer_events(PointerEvents::None)
        } else if data.members.len() > 1 {
            region.on_mouse_enter(move |_: &MouseEvent| hovered.set(Some(id)))
        } else {
            region
        }
    });

    if extras.self_destructing {
        bubble = bubble.child(note("暂不支持查看阅后即焚媒体").px(px(text_pad)));
    }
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

    let overlay_media_meta = has_photo
        && caption.is_none()
        && !m.info.caption_above
        && extras.link_preview.is_none()
        && m.poll().is_none()
        && !data.show_thread
        && extras.reactions.is_empty()
        && !matches!(m.info.sending, Sending::Failed { .. })
        && !data
            .members
            .iter()
            .any(|mm| mm.info.extras().media_spoiler && data.revealed_media.contains(&mm.id))
        && (m.info.stamp.is_some() || m.outgoing);

    let media_block: Option<View> = if data.members.len() > 1 {
        let tile_view = |member: &Message, dims: (f32, f32)| {
            let mut tile = view().gap(px(2.));
            if selecting {
                let target = member.id;
                tile = tile
                    .on_press(move || b.dispatch(Cmd::ToggleSelection(target)))
                    .test_id(&format!("select-tile-{target}"));
            } else {
                let target = member.id;
                tile = tile
                    .on_context_menu(context_menu(target))
                    .on_mouse_enter(move |_: &MouseEvent| hovered.set(Some(target)));
            }
            if let Some(media) = &member.media {
                let cell = card(b, member, media, row_index, range, Some(dims));
                tile = tile.child(if selecting {
                    view()
                        .pointer_events(PointerEvents::None)
                        .child(cell)
                        .into_element()
                } else {
                    cell
                });
            }
            if member.id != id
                && let Some(rt) = rich_text(
                    b,
                    member,
                    data.revealed.contains(&member.id),
                    highlight_query,
                    selectable,
                )
            {
                let part = text_region(
                    b,
                    member.id,
                    !selecting && data.selectable.contains(&member.id),
                    rt,
                )
                .px_1();
                tile = tile.child(if selecting {
                    part.pointer_events(PointerEvents::None)
                } else {
                    part
                });
            }
            if selecting && member.id != id {
                tile = tile.child(check(b, data, member.id));
            }
            tile
        };
        let mut grid = view()
            .gap(px(3.))
            .rounded_xl()
            .overflow_hidden()
            .test_id(&format!("album-{id}"));
        match data.members.as_slice() {
            [a, b_item] => {
                grid = grid.child(
                    row()
                        .gap(px(3.))
                        .child(tile_view(a, (152., 176.)))
                        .child(tile_view(b_item, (152., 176.))),
                );
            }
            [a, b_item, c] => {
                grid = grid.child(
                    row()
                        .gap(px(3.))
                        .items_start()
                        .child(tile_view(a, (182., 211.)))
                        .child(
                            view()
                                .gap(px(3.))
                                .child(tile_view(b_item, (122., 104.)))
                                .child(tile_view(c, (122., 104.))),
                        ),
                );
            }
            [a, b_item, c, d] => {
                grid = grid
                    .child(
                        row()
                            .gap(px(3.))
                            .child(tile_view(a, (152., 144.)))
                            .child(tile_view(b_item, (152., 144.))),
                    )
                    .child(
                        row()
                            .gap(px(3.))
                            .child(tile_view(c, (152., 144.)))
                            .child(tile_view(d, (152., 144.))),
                    );
            }
            members => {
                let (top, rest) = members.split_at(2);
                grid = grid.child(
                    row()
                        .gap(px(3.))
                        .child(tile_view(&top[0], (152., 134.)))
                        .child(tile_view(&top[1], (152., 134.))),
                );
                for chunk in rest.chunks(3) {
                    let w = match chunk.len() {
                        1 => 307.,
                        2 => 152.,
                        _ => 100.,
                    };
                    let mut line = row().gap(px(3.));
                    for member in chunk {
                        line = line.child(tile_view(member, (w, 102.)));
                    }
                    grid = grid.child(line);
                }
            }
        }
        Some(grid)
    } else {
        m.media
            .as_ref()
            .map(|media| view().child(card(b, m, media, row_index, range, None)))
    };

    let mut media_slot = media_block;
    if !overlay_media_meta && let Some(mb) = media_slot.take() {
        bubble = bubble.child(mb);
    }

    for member in &data.members {
        if !selecting
            && member.info.extras().media_spoiler
            && data.revealed_media.contains(&member.id)
        {
            let target = member.id;
            bubble = bubble.child(
                button(
                    if member.has_text_spoiler() {
                        "隐藏剧透媒体"
                    } else {
                        "隐藏剧透"
                    },
                    move || select(b, target, Action::ToggleMediaSpoiler),
                )
                .self_start(),
            );
        }
    }

    // Let plain messages share their last row with the timestamp when it fits.
    // Keep cards, reactions and multi-line text in their original reading order.
    let inline_time = m.media.is_none()
        && !m.text.contains('\n')
        && !extras.entities.iter().any(|e| rich::block(&e.kind))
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

    if let Some(translated) = &data.translation {
        bubble = bubble.child(
            view()
                .mx(px(text_pad))
                .mt_1()
                .border_l(px(2.))
                .border_l_color(ACCENT)
                .pl_2()
                .py(px(2.))
                .test_id(&format!("translation-{id}"))
                .child(note("译文").text_color(ACCENT))
                .child(text(translated.clone()).text_size(px(13.5)).text_color(INK)),
        );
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
            .child(note(&lp.description));
        if !selecting {
            link = link.on_press(move || select(b, id, Action::OpenMessageLink));
            if lp.has_instant_view() {
                let url = lp.url.clone();
                link = link.child(
                    btn_primary("即时阅读", move || {
                        b.dispatch(Cmd::OpenInstantView(url.clone()))
                    })
                    .role(AccessibilityRole::Button)
                    .flex_row_reverse()
                    .gap_1()
                    .child(icon_sized(Icon::File, 16., ON_BRAND))
                    .mt_1(),
                );
            }
        }
        bubble = bubble.child(link);
    }

    if let Some(p) = m.poll() {
        bubble = bubble.child(poll(b, id, p, selecting));
    }
    if data.show_thread {
        let mut btn = button(format!("{} 条评论", m.info.reply_count), move || {
            if !selecting {
                b.dispatch(Cmd::OpenCommentThread(id))
            }
        })
        .role(AccessibilityRole::Button)
        .flex_row_reverse()
        .gap_1()
        .child(icon_sized(Icon::Reply, 16., ACCENT))
        .test_id(&format!("comments-{id}"));
        if selecting {
            btn = btn.pointer_events(PointerEvents::None);
        }
        bubble = bubble.child(btn);
    }
    if let Sending::Failed { reason, can_retry } = &m.info.sending {
        bubble = bubble.child(
            note(format!("发送失败 · {reason}"))
                .px(px(text_pad))
                .text_color(DANGER),
        );
        if *can_retry && !selecting {
            bubble = bubble.child(btn_danger("重试发送", move || {
                b.dispatch(Cmd::RetryMessage(id))
            }));
        }
    }
    if !extras.reactions.is_empty() {
        bubble = bubble.child(row().px(px(text_pad)).flex_wrap().gap_1().children(
            extras.reactions.iter().enumerate().map(|(index, r)| {
                let mut pill = row()
                    .gap_1()
                    .px_2()
                    .py(px(3.))
                    .rounded_full()
                    .bg(if r.chosen { BRAND } else { FIELD })
                    .test_id(&format!("reaction-{id}-{index}"))
                    .child(
                        text(format!("{} {}", r.emoji, r.count))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if r.chosen { ON_BRAND } else { INK }),
                    )
                    .child(r.chosen.then(|| icon_sized(Icon::Check, 13., ON_BRAND)));
                if !selecting {
                    pill = pill
                        .role(AccessibilityRole::Button)
                        .accessibility_state(toggle_state(r.chosen))
                        .hover(|s| s.opacity(0.85))
                        .on_press(move || {
                            b.dispatch(Cmd::ToggleMessageReaction {
                                message_id: id,
                                index,
                            })
                        });
                }
                pill
            }),
        ));
    }

    // Bottom-right compact metadata row (views + edited + timestamp + vector checkmark).
    let meta_color = if overlay_media_meta {
        AVATAR_INK
    } else if sticker {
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
        meta_parts.push(format!("{} 次转发", extras.forward_count));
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
                    meta_row = meta_row.child(icon_sized(Icon::Clock, 12., meta_color));
                }
                Sending::Failed { .. } => {
                    meta_row = meta_row.child(icon_sized(Icon::Alert, 13., DANGER));
                }
                Sending::Sent => {
                    let glyph = if data.read { Icon::Read } else { Icon::Check };
                    meta_row = meta_row.child(icon_sized(glyph, 13., meta_color));
                }
            }
        }
        if overlay_media_meta && let Some(mb) = media_slot.take() {
            bubble = bubble.child(
                mb.child(
                    meta_row
                        .absolute()
                        .right(px(6.))
                        .bottom(px(6.))
                        .px_2()
                        .py(px(2.))
                        .rounded_full()
                        .bg(nsh_core::color::rgba(0x0000008c))
                        .pointer_events(PointerEvents::None),
                ),
            );
        } else {
            if let Some(mb) = media_slot.take() {
                bubble = bubble.child(mb);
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
    } else if let Some(mb) = media_slot.take() {
        bubble = bubble.child(mb);
    }

    let mut line = row().items_end().gap_2();
    if selecting {
        line = line.child(check(b, data, id));
        // In batch mode tapping the row must not follow a link, reveal a
        // spoiler, start a player or open the media viewer.
        if data.members.len() == 1 {
            line = line.on_press(move || b.dispatch(Cmd::ToggleSelection(id)));
            bubble = bubble
                .pointer_events(PointerEvents::BoxOnly)
                .on_press(move || b.dispatch(Cmd::ToggleSelection(id)));
        }
    }
    if group {
        line = line.child(if last {
            avatar::face(b, peer, &data.sender, data.avatar, 32.)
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
    if !selecting && !extras.inline_keyboard.is_empty() {
        column = column.child(view().gap_1().test_id(&format!("bot-{id}")).children(
            extras.inline_keyboard.iter().enumerate().map(|(r, keys)| {
                row()
                    .gap_1()
                    .flex_wrap()
                    .children(keys.iter().enumerate().map(|(col, key)| {
                        let (glyph, action) = inline_action(&key.kind);
                        row()
                            .flex_1()
                            .min_w(px(100.))
                            .min_h(px(if touch { 44. } else { 34. }))
                            .gap_1()
                            .py_2()
                            .px_2()
                            .rounded_xl()
                            .bg(PANEL)
                            .border_1()
                            .border_color(DIVIDER)
                            .shadow_2xs()
                            .justify_center()
                            .hover(|s| s.bg(SURFACE_HOVER))
                            .active(|s| s.bg(ACTIVE))
                            .role(AccessibilityRole::Button)
                            .accessibility_description(action)
                            .tooltip(note(action).bg(PANEL).p_1().rounded_md())
                            .test_id(&format!("inline-{id}-{r}-{col}"))
                            .on_press(move || {
                                b.dispatch(Cmd::TriggerInlineButton {
                                    message_id: id,
                                    row: r,
                                    col,
                                })
                            })
                            .child(icon_sized(glyph, 15., ACCENT))
                            .child(
                                text(key.text.clone())
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ACCENT)
                                    .min_w(px(0.))
                                    .flex_shrink(1.),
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
                    icon_btn(Icon::Repeat, "复读到当前会话", move || {
                        b.dispatch(Cmd::RepeatMessage(id))
                    })
                    .label("复读到当前会话")
                    .test_id(&format!("repeat-{id}"))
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
                if hovered
                    .get_untracked()
                    .is_some_and(|target| (id..=last_id).contains(&target))
                {
                    hovered.set(None)
                }
            });
        let show_pill = move || {
            hovered
                .get()
                .is_some_and(|target| (id..=last_id).contains(&target))
        };
        if m.outgoing {
            line = line.child(when(show_pill, hover_pill)).child(column);
        } else {
            line = line.child(column).child(when(show_pill, hover_pill));
        }
        return Some(outer.child(line));
    }

    Some(outer.child(line.child(column)))
}

fn inline_action(kind: &InlineButtonKind) -> (Icon, &'static str) {
    match kind {
        InlineButtonKind::CopyText(_) => (Icon::Copy, "复制文本"),
        InlineButtonKind::WebApp(_) => (Icon::External, "打开网页应用"),
        InlineButtonKind::LoginUrl(_) => (Icon::User, "打开登录链接"),
        InlineButtonKind::SwitchInline(_) => (Icon::Search, "切换到机器人搜索"),
        InlineButtonKind::Url(_) => (Icon::Link, "打开链接"),
        InlineButtonKind::Callback(_) => (Icon::Reply, "发送给机器人"),
        InlineButtonKind::Other => (Icon::Help, "暂不支持此按钮类型"),
    }
}

fn check(b: Bridge, data: &RowContent, id: i64) -> View {
    let on = data.checked.contains(&id);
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
        Detail::Checklist { title, tasks } => Some(
            view()
                .min_w(px(210.))
                .p_2()
                .gap_1()
                .rounded_xl()
                .bg(FIELD)
                .test_id(&format!("checklist-{id}"))
                .child(
                    text(if title.is_empty() {
                        "清单".to_owned()
                    } else {
                        title.clone()
                    })
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .children(tasks.iter().map(|t| {
                    let tid = t.id;
                    let next = !t.completed;
                    row()
                        .gap_2()
                        .py(px(2.))
                        .items_center()
                        .test_id(&format!("checklist-task-{id}-{tid}"))
                        .on_press(move || {
                            b.dispatch(Cmd::ToggleChecklistTask {
                                message_id: id,
                                task_id: tid,
                                done: next,
                            })
                        })
                        .child(icon_sized(
                            if t.completed {
                                Icon::Check
                            } else {
                                Icon::Select
                            },
                            15.,
                            if t.completed { ACCENT } else { MUTED },
                        ))
                        .child(
                            text(t.text.clone())
                                .text_size(px(13.))
                                .text_color(if t.completed { MUTED } else { INK })
                                .flex_1(),
                        )
                })),
        ),
        Detail::Service { .. } => None,
    }
}
