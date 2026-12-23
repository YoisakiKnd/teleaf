use super::*;

pub(super) fn folder_tabs(frame: &mut Frame, app: &mut App, area: Rect) {
    app.hit_targets.push((area, Target::Panel(Pane::Folders)));
    let lists = app.store.chat_lists();
    let available = area.width.saturating_sub(6);
    let tab_widths: Vec<u16> = lists
        .iter()
        .map(|(_, name)| {
            ((text_width(name.as_str()) as u16) + 3)
                .clamp(7, 11)
                .min(available.max(1))
        })
        .collect();
    // Clamp folder_offset so the rightmost visible group still fills the bar.
    let mut max_offset = lists.len().saturating_sub(1);
    let mut tail_used = 0u16;
    for (idx, &w) in tab_widths.iter().enumerate().rev() {
        if tail_used + w <= available {
            tail_used += w;
            max_offset = idx;
        } else {
            break;
        }
    }
    app.folder_offset = app.folder_offset.min(max_offset);
    let can_prev = app.folder_offset > 0;
    let prev_rect = Rect::new(area.x, area.y, 2.min(area.width), 1);
    frame.render_widget(
        Paragraph::new("‹")
            .style(Style::default().fg(if can_prev {
                palette().muted
            } else {
                palette().border
            }))
            .alignment(Alignment::Center),
        prev_rect,
    );
    app.hit_targets.push((prev_rect, Target::FolderPage(-1)));

    let mut x = area.x.saturating_add(2);
    let limit = area.right().saturating_sub(4);
    let mut shown_end = app.folder_offset;
    for (index, ((list, name), &width)) in lists
        .iter()
        .zip(&tab_widths)
        .enumerate()
        .skip(app.folder_offset)
    {
        let remaining = limit.saturating_sub(x);
        if remaining == 0 {
            break;
        }
        let rect_w = if shown_end == app.folder_offset {
            width.min(remaining)
        } else if width <= remaining {
            width
        } else {
            break;
        };
        let rect = Rect::new(x, area.y, rect_w, 1);
        let label = crate::text::ellipsize(
            &format!(
                "{}{}",
                if *list == app.store.selected_list {
                    "●"
                } else {
                    " "
                },
                name
            ),
            usize::from(rect.width),
        );
        target_button(frame, app, rect, &label, Target::Folder(*list));
        x = x.saturating_add(rect_w);
        shown_end = index + 1;
    }

    let can_next = shown_end < lists.len();
    let next_rect = Rect::new(area.right().saturating_sub(4), area.y, 2.min(area.width), 1);
    frame.render_widget(
        Paragraph::new("›")
            .style(Style::default().fg(if can_next {
                palette().muted
            } else {
                palette().border
            }))
            .alignment(Alignment::Center),
        next_rect,
    );
    app.hit_targets.push((next_rect, Target::FolderPage(1)));
    button(
        frame,
        app,
        Rect::new(area.right().saturating_sub(2), area.y, 2, 1),
        "▾",
        Action::Folders,
    );
}

pub(super) fn chat_list(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    focused: bool,
    bordered: bool,
) {
    app.hit_targets.push((area, Target::Panel(Pane::Chats)));
    let ids = app.filtered_chats();
    let mut inner = area;
    if bordered {
        let custom = app.store.chat_lists().len() > 2;
        let header = Rect::new(area.x, area.y, area.width - 1, 1);
        let name = app.store.list_name();
        let style = palette()
            .surface_base()
            .fg(if focused {
                palette().accent
            } else {
                palette().text
            })
            .add_modifier(Modifier::BOLD);
        let label = if custom {
            format!("{} · {}", name, ids.len())
        } else {
            format!("[{name} ▾] · {}", ids.len())
        };
        draw_line(
            frame,
            header,
            &Line::raw(text::ellipsize(&label, header.width.into())),
            style,
        );
        if !custom {
            let other = if app.store.selected_list == crate::store::ChatList::Main {
                crate::store::ChatList::Archive
            } else {
                crate::store::ChatList::Main
            };
            app.hit_targets
                .push((Rect { width: 8, ..header }, Target::Folder(other)));
        }
        if custom {
            folder_tabs(
                frame,
                app,
                Rect {
                    y: header.y + 1,
                    ..header
                },
            );
        }
        let top = 1 + u16::from(custom);
        inner.y += top;
        inner.height -= top;
        if inner.height % 2 == 1 {
            inner.height -= 1;
            button(
                frame,
                app,
                Rect {
                    y: inner.bottom(),
                    ..header
                },
                "Ctrl+K 找会话",
                Action::QuickSwitch,
            );
        }
        if area.width >= 20 {
            frame.render_widget(
                Block::new()
                    .borders(Borders::RIGHT)
                    .border_style(Style::default().fg(palette().border)),
                area,
            );
        }
    }
    if ids.is_empty() {
        empty(
            frame,
            inner,
            if app.store.exhausted_lists.contains(&app.store.selected_list) {
                "此分组暂无会话"
            } else {
                "正在加载会话…"
            },
            "按 m 加载会话",
        );
        return;
    }
    let selected = ids
        .iter()
        .position(|id| Some(*id) == app.selected_chat)
        .unwrap_or(0);
    let visible = usize::from(inner.height / 2).max(1);
    app.chat_visible = visible;
    if app.reveal_chat {
        if selected < app.chat_offset {
            app.chat_offset = selected;
        } else if selected >= app.chat_offset + visible {
            app.chat_offset = selected + 1 - visible;
        }
        app.reveal_chat = false;
    }
    app.chat_offset = app.chat_offset.min(ids.len().saturating_sub(visible));
    let start = app.chat_offset;
    let mut pinned = false;
    for (row, &id) in ids.iter().skip(start).take(visible).enumerate() {
        let Some(chat) = app.core.store.chat(id) else {
            continue;
        };
        let y = inner.y + (row * 2) as u16;
        let rect = Rect::new(inner.x, y, inner.width - 1, 2);
        let active = Some(id) == app.store.active_chat;
        let chosen = Some(id) == app.selected_chat;
        let status = app.store.chat_status(chat);
        crate::track_presence(&mut app.core.presence_deadline, status);
        let accent = Style::default().fg(palette().accent);
        let muted = if chosen {
            palette().muted_on_selection()
        } else {
            palette().muted_style()
        };
        let base = if chosen {
            palette().selection()
        } else {
            palette().base()
        };
        let marker = if status.is_online(crate::store::unix_now()) {
            "● "
        } else if active {
            "· "
        } else {
            ""
        };
        let stamp = chat.last_stamp.map_or_else(String::new, |s| s.time());
        let width = usize::from(rect.width.saturating_sub(2));
        let budget = width.saturating_sub(text_width(marker) + stamp.len());
        let title = text::ellipsize(
            &chat.title,
            budget.saturating_sub(usize::from(!stamp.is_empty())),
        );
        let title_style =
            if active { accent } else { Style::default() }.add_modifier(Modifier::BOLD);
        let padding = budget.saturating_sub(text_width(&title));
        let line = Line::from(vec![
            Span::styled(if chosen { "› " } else { "  " }, accent),
            Span::styled(marker, accent),
            Span::styled(title, title_style),
            Span::raw(" ".repeat(padding)),
            Span::styled(stamp, muted),
        ]);
        draw_line(
            frame,
            Rect { height: 1, ..rect },
            &line,
            if pinned && !chat.pinned {
                base.add_modifier(Modifier::UNDERLINED)
                    .bg(if chosen {
                        palette().selected
                    } else {
                        palette().surface
                    })
                    .add_modifier(Modifier::BOLD)
            } else {
                base
            },
        );
        pinned = chat.pinned;
        let unread = match chat.unread {
            1..=999 => format!(" {} ", chat.unread),
            1000.. => " 999+ ".into(),
            _ if chat.is_marked_as_unread => " ● ".into(),
            _ => String::new(),
        };
        let tags = [
            (chat.muted, "⊘ "),
            (chat.pinned, "★ "),
            (chat.mention_count > 0, "@ "),
        ]
        .into_iter()
        .filter_map(|(on, t)| on.then_some(t))
        .collect::<String>();
        let badge_width = text_width(&tags) + text_width(&unread);
        let budget = width.saturating_sub(badge_width);
        let limit = budget.saturating_sub(usize::from(badge_width > 0));
        let draft = app
            .local_draft_preview(id)
            .or_else(|| (!chat.draft_preview.is_empty()).then_some(chat.draft_preview.as_str()));
        let (preview, style) = if !chat.typing.is_empty() {
            (excerpt(&chat.typing, limit), accent)
        } else if let Some(draft) = draft {
            (
                text::ellipsize(&format!("[草稿] {}", excerpt(draft, limit)), limit),
                muted,
            )
        } else if chat.preview.is_empty() {
            ("暂无消息".into(), muted)
        } else {
            (excerpt(&chat.preview, limit), muted)
        };
        let padding = budget.saturating_sub(text_width(&preview));
        let badge = if chat.muted {
            muted.bg(palette().surface)
        } else {
            palette().primary()
        };
        let line = Line::from(vec![
            Span::raw("  "),
            Span::styled(preview, style),
            Span::raw(" ".repeat(padding)),
            Span::styled(tags, muted),
            Span::styled(unread, badge),
        ]);
        draw_line(
            frame,
            Rect {
                height: 1,
                y: y + 1,
                ..rect
            },
            &line,
            base,
        );
        app.hit_targets.push((rect, Target::Chat(id)));
    }
    scrollbar(
        frame,
        app,
        inner,
        Pane::Chats,
        start,
        ids.len().saturating_sub(visible),
    );
}
