use super::*;

fn bottom_input(app: &App) -> (InputMode, &str, usize) {
    if app.input_mode == InputMode::Search {
        app.draft_source().unwrap_or((InputMode::Off, "", 0))
    } else {
        (app.input_mode, &app.draft, app.draft_cursor)
    }
}

pub(super) fn composer_height(app: &App, column_width: u16, column_height: u16) -> u16 {
    let (mode, value, _) = bottom_input(app);
    if !app.multi_select.is_empty() || matches!(mode, InputMode::React(_)) {
        return 2;
    }
    if mode == InputMode::Off && value.is_empty() {
        return if column_height >= 16 { 3 } else { 2 };
    }
    let min_rows = if column_height >= 16 { 2 } else { 1 };
    let rows =
        text::row_count(value, usize::from(column_width.saturating_sub(1)).max(1)).max(min_rows);
    (2 + rows).clamp(3, usize::from(column_height.saturating_sub(5).clamp(3, 8))) as u16
}

fn input_field(frame: &mut Frame, app: &mut App, area: Rect, hint: &str) {
    app.composer_width = usize::from(area.width.saturating_sub(1)).max(1);
    let value = app.draft.clone();
    editor(
        frame,
        app,
        area,
        Editor::Composer,
        &value,
        app.draft_cursor,
        false,
    );
    if value.is_empty() {
        frame.render_widget(
            Paragraph::new(text::ellipsize(hint, usize::from(area.width)))
                .style(palette().muted_style()),
            area,
        );
    }
}

pub(super) fn search_bar(frame: &mut Frame, app: &mut App, area: Rect) {
    frame.buffer_mut().set_style(area, palette().surface_base());
    let filter = format!(
        "[{} ↻{}]",
        app.parity.filter.label(),
        if area.width >= 40 { " Ctrl+F" } else { "" }
    );
    let parts = Layout::horizontal([
        Constraint::Min(1),
        Constraint::Length(text_width(&filter) as u16 + 1),
        Constraint::Length(6),
        Constraint::Length(3),
    ])
    .split(area);
    input_field(frame, app, parts[0], "搜索关键词或 /date YYYY-MM-DD");
    button(frame, app, parts[1], &filter, Action::CycleMediaFilter);
    button(frame, app, parts[2], "[查找]", Action::Submit);
    button(frame, app, parts[3], "[×]", Action::Cancel);
}

fn reactions(frame: &mut Frame, app: &mut App, area: Rect) {
    frame.buffer_mut().set_style(area, palette().surface_base());
    let choices = app.reaction_choices();
    let gap = usize::from(area.width >= 32);
    let mut x = area.x;
    let mut cells = Vec::with_capacity(8);
    for (idx, reaction) in choices
        .iter()
        .skip(app.parity.reaction_page * 8)
        .take(8)
        .enumerate()
    {
        let emoji = match reaction {
            crate::parity::ReactionChoice::Custom(id) => app.store.custom_emoji(*id).unwrap_or("✦"),
            _ => reaction.label(),
        };
        let label = format!("{}{}", idx + 1, emoji);
        let width = text_width(&label) as u16;
        if x + width > area.right() {
            break;
        }
        cells.push((Rect::new(x, area.y, width, 1), label));
        x += width + gap as u16;
    }
    let pages = choices.len().div_ceil(8);
    for (idx, (cell, label)) in cells.into_iter().enumerate() {
        target_button(
            frame,
            app,
            cell,
            &label,
            Target::Command(Action::QuickReact(idx)),
        );
    }
    if pages > 1 || x == area.x {
        let hint = if pages > 1 {
            format!("PgUp/PgDn {}/{}", app.parity.reaction_page + 1, pages)
        } else {
            "此消息没有可用回应".into()
        };
        if area.right().saturating_sub(x) >= text_width(&hint) as u16 {
            draw_line(
                frame,
                Rect::new(x, area.y, area.right() - x, 1),
                &muted(hint),
                palette().surface_base(),
            );
        }
    }
    let row = Rect::new(area.x, area.y + 1, area.width, 1);
    let fields = Layout::horizontal([
        Constraint::Min(1),
        Constraint::Length(7),
        Constraint::Length(3),
    ])
    .split(row);
    input_field(
        frame,
        app,
        fields[0],
        if pages > 1 {
            "输入表情 · PgUp/PgDn"
        } else {
            "表情回应 · 输入表情"
        },
    );
    button(frame, app, fields[1], "[回应]", Action::Submit);
    button(frame, app, fields[2], "[×]", Action::Cancel);
}

pub(super) fn assist_height(
    app: &App,
    available: u16,
    popup: Option<&teleaf_core::completion::ComposerPopup>,
) -> u16 {
    if !app.multi_select.is_empty()
        || matches!(app.input_mode, InputMode::Search | InputMode::React(_))
    {
        return 0;
    }
    if let Some(popup) = popup {
        let rows = popup.len().clamp(1, 8) as u16;
        // 1 header row + up to 8 item rows (or compact single row when tiny)
        let needed = if available <= 2 { rows } else { rows + 1 };
        return available.min(needed);
    }
    let Some(k) = app
        .keyboard()
        .filter(|k| !k.rows.is_empty() && !matches!(app.input_mode, InputMode::Edit(_)))
    else {
        return 0;
    };
    let rows = if k.hidden {
        0
    } else {
        k.rows.len().min(if k.resize { 2 } else { 4 })
    };
    available.min(1 + rows as u16)
}
pub(super) fn assist(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    popup: Option<&teleaf_core::completion::ComposerPopup>,
) {
    if area.is_empty() {
        return;
    }
    let row = |i: usize| Rect::new(area.x, area.y + i as u16, area.width, 1);
    let visible = usize::from(area.height);
    if let Some(popup) = popup {
        use teleaf_core::completion::PopupMode;
        let show_header = visible >= 2;
        let list_top = usize::from(show_header);
        let list_rows = visible.saturating_sub(list_top).min(8);
        if show_header {
            let suffix = match &popup.mode {
                PopupMode::InlineBot(s) if !s.next_offset.is_empty() => " · Enter 发送 · 更多",
                PopupMode::InlineBot(_) => " · Enter 发送",
                _ => " · Tab/Enter 选择 · Esc 关闭",
            };
            let title = format!(" ▸ {} ({}){}", popup.title(), popup.len(), suffix);
            draw_line(
                frame,
                row(0),
                &Line::styled(
                    text::ellipsize(&title, area.width.into()),
                    Style::default()
                        .fg(palette().accent)
                        .add_modifier(Modifier::BOLD),
                ),
                palette().surface_base(),
            );
        }
        let items: Vec<(String, String)> = match &popup.mode {
            PopupMode::Mentions { items, .. } => items
                .iter()
                .map(|m| {
                    let role = m
                        .role
                        .badge()
                        .map(|b| format!(" [{b}]"))
                        .unwrap_or_default();
                    let handle = if !m.username.is_empty() {
                        format!("@{}", m.username)
                    } else {
                        "[按姓名提及]".into()
                    };
                    (format!("{}{role}", m.name), handle)
                })
                .collect(),
            PopupMode::InlineBot(s) => s
                .results
                .iter()
                .map(|r| {
                    let prefix = if !r.emoji.is_empty() {
                        format!("{} ", r.emoji)
                    } else {
                        format!("[{}] ", r.kind.label())
                    };
                    (format!("{prefix}{}", r.title), r.description.clone())
                })
                .collect(),
            PopupMode::Commands { items, .. } => items
                .iter()
                .map(|c| (c.insert.clone(), c.description.clone()))
                .collect(),
            PopupMode::Emoji { items, .. } => items
                .iter()
                .map(|e| (e.emoji.clone(), e.shortcode.clone()))
                .collect(),
        };
        if items.is_empty() {
            if list_rows > 0 {
                let empty_hint = match &popup.mode {
                    PopupMode::InlineBot(s) if s.loading => " 正在向机器人查询结果…",
                    PopupMode::InlineBot(s) if s.failed => " 行内查询失败",
                    PopupMode::Mentions { loading: true, .. } => " 正在搜索群成员…",
                    _ => " 暂无结果",
                };
                draw_line(
                    frame,
                    row(list_top),
                    &muted(empty_hint),
                    palette().surface_base(),
                );
            }
            return;
        }
        let selected = app.completion.selected.min(items.len() - 1);
        let start = (selected + 1).saturating_sub(list_rows.max(1));
        let left_col = usize::from(area.width).clamp(10, 28);
        for (i, (s, d)) in items.iter().enumerate().skip(start).take(list_rows.max(1)) {
            let r = row(list_top + (i - start));
            let left = text::ellipsize(s, left_col);
            let pad = left_col.saturating_sub(text_width(&left));
            let right_budget = usize::from(area.width).saturating_sub(left_col + 3);
            let right = text::ellipsize(d, right_budget);
            let line = if right.is_empty() {
                Line::from(format!(" {left}"))
            } else {
                Line::from(vec![
                    Span::raw(format!(" {left}{}", " ".repeat(pad))),
                    Span::styled(
                        format!("  {right}"),
                        if i == selected {
                            palette().muted_on_selection()
                        } else {
                            palette().muted_style()
                        },
                    ),
                ])
            };
            draw_line(
                frame,
                r,
                &line,
                if i == selected {
                    palette().selection()
                } else {
                    palette().surface_base()
                },
            );
            app.hit_targets
                .push((r, Target::Command(Action::Complete(i))));
        }
        return;
    }
    let Some(k) = app.keyboard().cloned() else {
        return;
    };
    let mut offset = 0;
    let current = k
        .rows
        .iter()
        .position(|buttons| {
            offset += buttons.len();
            k.selected < offset
        })
        .unwrap_or(0);
    let heading = format!(
        "[⌨ 键盘 F8] {}/{} {}",
        current + 1,
        k.rows.len(),
        k.placeholder
    );
    button(frame, app, row(0), &heading, Action::BotToggle);
    let start = (current + 2).saturating_sub(visible);
    let mut index = k.rows.iter().take(start).map(Vec::len).sum::<usize>();
    for (i, buttons) in k.rows.iter().skip(start).take(visible - 1).enumerate() {
        let cells = Layout::horizontal(vec![
            Constraint::Ratio(1, buttons.len() as u32);
            buttons.len()
        ])
        .split(row(i + 1));
        for (cell, btn) in cells.iter().zip(buttons) {
            let selected = k.focused && index == k.selected;
            let prefix = match &btn.kind {
                teleaf_core::store::ReplyButtonKind::Text => "",
                teleaf_core::store::ReplyButtonKind::RequestPhoneNumber => "📞",
                teleaf_core::store::ReplyButtonKind::RequestPoll { .. } => "📊",
                teleaf_core::store::ReplyButtonKind::WebApp(_) => "🌐",
            };
            draw_line(
                frame,
                *cell,
                &Line::from(text::ellipsize(
                    &format!("[{prefix}{}]", btn.text),
                    cell.width.into(),
                )),
                if selected {
                    palette().selection()
                } else {
                    palette().surface_base()
                },
            );
            app.hit_targets
                .push((*cell, Target::Command(Action::BotSend(index))));
            index += 1;
        }
    }
}
pub(super) fn composer(frame: &mut Frame, app: &mut App, area: Rect) {
    let searching = app.input_mode == InputMode::Search;
    app.hit_targets.push((
        area,
        if searching {
            Target::Command(Action::Write)
        } else {
            Target::Composer
        },
    ));
    if matches!(app.input_mode, InputMode::React(_)) {
        reactions(frame, app, area);
        return;
    }
    let (mode, value, position) = bottom_input(app);
    let idle = mode == InputMode::Off && value.is_empty();
    let editing = matches!(mode, InputMode::Edit(_));
    let header = Rect::new(area.x, area.y, area.width, 1);
    let tools = Rect::new(area.x, area.bottom() - 1, area.width, 1);
    frame
        .buffer_mut()
        .set_style(tools, palette().surface_base());
    if idle {
        draw_line(
            frame,
            header,
            &Line::styled(
                "─".repeat(area.width.into()),
                Style::default().fg(palette().border),
            ),
            palette().base(),
        );
        let hint = if app.has_recovery() {
            "F12 恢复上次输入 · Ctrl+F12 丢弃备份"
        } else if app.has_failed_draft() {
            "F12 恢复未发送的草稿"
        } else if app.has_failed_submissions() {
            "Shift+F12 查看发送失败记录"
        } else if area.width >= 32 {
            "点击写消息（或按 i）"
        } else {
            "点击写消息 · i"
        };
        if area.height >= 3 {
            let prompt = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
            draw_line(frame, prompt, &muted(hint), palette().base());
        } else {
            draw_line(
                frame,
                Rect {
                    width: area.width.saturating_sub(12),
                    ..tools
                },
                &muted(hint),
                palette().surface_base(),
            );
        }
    } else {
        let rows = text::rows(value, usize::from(area.width - 1));
        let current = rows
            .iter()
            .rposition(|r| r.start <= text::cursor(value, position))
            .unwrap_or(0)
            + 1;
        let hint = if app.has_recovery() {
            " · F12 恢复 · Ctrl+F12 丢弃备份".to_owned()
        } else if app.has_failed_draft() {
            " · F12 恢复失败草稿".to_owned()
        } else if app.has_failed_submissions() {
            " · Shift+F12 查看发送失败记录".to_owned()
        } else if rows.len() > 1 {
            format!(" · 第 {current}/{} 行", rows.len())
        } else {
            String::new()
        };
        let reply = matches!(mode, InputMode::Reply(_));
        let silent_in_header = !editing && tools.width < 36 && app.silent_send;
        let header_offset = 8 * u16::from(silent_in_header);
        let title_area = Rect {
            x: header.x + header_offset,
            width: header.width.saturating_sub(header_offset),
            ..header
        };
        let budget = usize::from(title_area.width.saturating_sub(3 * u16::from(reply)))
            .saturating_sub(text_width(&hint));
        let mut title = match mode {
            InputMode::Reply(_) => "回复消息",
            InputMode::Edit(_) => "编辑消息",
            InputMode::Off => "草稿",
            _ => "写消息",
        }
        .to_owned();
        if let InputMode::Reply(id) | InputMode::Edit(id) = mode
            && let Some(m) = app.active_messages().iter().find(|m| m.id == id)
        {
            let body = if m.has_spoiler() && !app.revealed_spoilers.contains(&id) {
                "[剧透]"
            } else {
                if reply {
                    app.reply_quote.as_deref().unwrap_or(&m.text)
                } else {
                    &m.text
                }
            };
            title.push_str(&format!(
                " · {}：{}",
                app.store.sender_label(m),
                excerpt(body, budget)
            ));
        }
        draw_line(
            frame,
            title_area,
            &Line::from(vec![
                Span::styled(
                    text::ellipsize(&title, budget),
                    Style::default().fg(palette().accent),
                ),
                Span::raw(hint),
            ]),
            palette().surface_base(),
        );
        let field = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
        if searching {
            let start = current.saturating_sub(field.height.into());
            for (i, row) in rows
                .iter()
                .skip(start)
                .take(field.height.into())
                .enumerate()
            {
                draw_line(
                    frame,
                    Rect::new(field.x, field.y + i as u16, field.width, 1),
                    &Line::raw(&value[row.start..row.end]),
                    palette().base(),
                );
            }
        } else {
            let placeholder = app
                .keyboard()
                .filter(|_| !editing)
                .map(|k| k.placeholder.clone())
                .unwrap_or_default();
            input_field(frame, app, field, &placeholder);
            if reply {
                button(
                    frame,
                    app,
                    Rect::new(area.right() - 3, area.y, 3, 1),
                    "[×]",
                    Action::Cancel,
                );
            }
        }
    }
    if editing {
        draw_line(
            frame,
            Rect {
                width: tools.width - 15,
                ..tools
            },
            &muted("Markdown"),
            palette().surface_base(),
        );
        button(
            frame,
            app,
            Rect::new(tools.right() - 15, tools.y, 7, 1),
            "[取消]",
            Action::Cancel,
        );
    } else {
        let compact = idle && area.height < 3;
        let w = if compact { 4 } else { 7 };
        let start = if compact { tools.right() - 12 } else { tools.x };
        let labels = if compact {
            ["[图]", "[件]", "[贴]"]
        } else {
            ["[图片]", "[文件]", "[贴纸]"]
        };
        for (i, action) in [Action::Photo, Action::File, Action::Stickers]
            .into_iter()
            .enumerate()
        {
            button(
                frame,
                app,
                Rect::new(start + i as u16 * w, tools.y, w, 1),
                labels[i],
                action,
            );
        }
    }
    if !editing && !idle && tools.width >= 36 {
        button(
            frame,
            app,
            Rect::new(tools.x + 21, tools.y, 7, 1),
            if app.silent_send {
                "[静音]"
            } else {
                "[响铃]"
            },
            Action::Silent,
        );
    } else if !editing && app.silent_send {
        button(
            frame,
            app,
            Rect::new(header.x, header.y, 7, 1),
            "[静音]",
            Action::Silent,
        );
    }
    if !idle {
        button(
            frame,
            app,
            Rect::new(tools.right() - 8, tools.y, 8, 1),
            if editing { "[保存]" } else { "[发送]" },
            if searching {
                Action::Write
            } else {
                Action::Submit
            },
        );
    }
}
