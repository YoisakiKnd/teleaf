use super::*;

pub(super) fn button(frame: &mut Frame, app: &mut App, area: Rect, label: &str, action: Action) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let pressed = (app.active_overlay() == Some(ActiveOverlay::Settings)
        && app.settings_focus == Some(action))
        || (app.active_overlay() == Some(ActiveOverlay::ChatInfo)
            && app.info_focus == Some(action))
        || app
            .mouse_press
            .is_some_and(|(_, target)| target == Target::Command(action));
    let primary = matches!(action, Action::Submit | Action::Confirm);
    let destructive =
        action == Action::Delete || (action == Action::Confirm && app.confirm_delete.is_some());
    let style = if primary && !destructive {
        palette().primary()
    } else if pressed {
        palette()
            .selection()
            .fg(if destructive {
                palette().error
            } else {
                palette().text
            })
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(if destructive {
            palette().error
        } else {
            palette().muted
        })
    };
    // A compact filled label keeps the border and whitespace quiet. The whole
    // original button rectangle remains clickable, including its surrounding space.
    let label_width = (text_width(label) as u16 + if primary { 2 } else { 0 }).min(area.width);
    let visual = Rect::new(
        area.x + (area.width - label_width) / 2,
        area.y,
        label_width,
        area.height,
    );
    frame.render_widget(
        Paragraph::new(label)
            .style(style)
            .alignment(Alignment::Center),
        visual,
    );
    app.hit_targets.push((area, Target::Command(action)));
}

pub(super) fn target_button(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    label: &str,
    target: Target,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let selected = matches!(target, Target::Folder(list) if list == app.store.selected_list);
    let pressed = app
        .mouse_press
        .is_some_and(|(_, pressed)| pressed == target);
    let style = if selected {
        palette()
            .selection()
            .fg(palette().accent)
            .add_modifier(Modifier::BOLD)
    } else if pressed {
        palette().selection()
    } else {
        palette().muted_style()
    };
    frame.render_widget(
        Paragraph::new(label)
            .style(style)
            .alignment(Alignment::Center),
        area,
    );
    app.hit_targets.push((area, target));
}

pub(super) fn modal(frame: &mut Frame, app: &mut App, area: Rect, title: &str) -> Rect {
    let title = crate::text::ellipsize(title, usize::from(area.width.saturating_sub(10)).max(1));
    let inner = dialog(frame, area, &title);
    app.hit_targets.push((area, Target::Modal));
    app.hit_targets.push((inner, Target::Panel(Pane::Modal)));
    let close = Rect::new(area.right().saturating_sub(5), area.y, 3.min(area.width), 1);
    button(frame, app, close, "[×]", Action::Cancel);
    inner
}

pub(super) fn scrollbar(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    pane: Pane,
    top: usize,
    maximum: usize,
) {
    if maximum == 0 || area.height < 2 || area.width == 0 {
        return;
    }
    app.scrollbars.push((pane, area, maximum));
    let thumb = top * usize::from(area.height - 1) / maximum;
    for row in 0..area.height {
        let cell = Rect::new(area.right() - 1, area.y + row, 1, 1);
        frame.render_widget(
            Paragraph::new(if usize::from(row) == thumb {
                "┃"
            } else if matches!(pane, Pane::Chats | Pane::Timeline) {
                "│"
            } else {
                " "
            })
            .style(Style::default().fg(if usize::from(row) == thumb {
                palette().accent
            } else {
                palette().border
            })),
            cell,
        );
        app.hit_targets.push((
            cell,
            Target::Scroll(
                pane,
                usize::from(row) * maximum / usize::from(area.height - 1),
            ),
        ));
    }
}

pub(super) fn panel_with_style(title: String, focused: bool, base: Style) -> Block<'static> {
    let label = if focused && !title.is_empty() {
        format!("▸ {title}")
    } else {
        title
    };
    panel_with_title(Line::from(label), focused, base)
}

pub(super) fn panel_with_title(title: Line<'static>, focused: bool, base: Style) -> Block<'static> {
    let title = title.style(
        Style::default()
            .fg(if focused {
                palette().accent
            } else {
                palette().text
            })
            .add_modifier(Modifier::BOLD),
    );
    Block::default()
        .style(base)
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(
            Style::default()
                .fg(if focused {
                    palette().accent
                } else {
                    palette().border
                })
                .add_modifier(if focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        )
}

pub(super) fn panel(title: impl Into<String>, focused: bool) -> Block<'static> {
    panel_with_style(title.into(), focused, palette().base())
}

pub(super) fn muted(text: impl Into<String>) -> Line<'static> {
    Line::styled(text.into(), palette().muted_style())
}

pub(super) fn is_error_notice(text: &str) -> bool {
    text.contains("失败")
        || text.starts_with("无法")
        || text.starts_with("暂不能")
        || text.starts_with("这条消息当前不允许")
        || text.starts_with("选中文字超过")
        || text.starts_with("本次运行的剪贴板")
}

// Flatten and truncate only the visible prefix. A long reply must not copy its
// full body into a one-line composer title on every keystroke.
pub(super) fn excerpt(value: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let mut output = String::new();
    let mut used = 0;
    for grapheme in value.graphemes(true) {
        let grapheme = if grapheme.chars().any(char::is_control) {
            " "
        } else {
            grapheme
        };
        let size = grapheme_width(grapheme);
        if used + size > width
            || output.len().saturating_add(grapheme.len()) > width.saturating_mul(16).max(32)
        {
            while used >= width {
                let (index, last) = output
                    .grapheme_indices(true)
                    .next_back()
                    .expect("nonempty prefix");
                used = used.saturating_sub(grapheme_width(last));
                output.truncate(index);
            }
            output.push('…');
            break;
        }
        output.push_str(grapheme);
        used += size;
    }
    output
}

pub(super) fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

pub(super) fn dialog(frame: &mut Frame, area: Rect, title: &str) -> Rect {
    sanitize_wide_boundary(frame, area);
    frame.render_widget(Clear, area);
    let block = panel_with_style(title.to_owned(), true, palette().surface_base());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    inner
}

pub(super) fn empty(frame: &mut Frame, area: Rect, title: &str, hint: &str) {
    let inner = centered(area, area.width.saturating_sub(4), 4);
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(
                title.to_owned(),
                Style::default()
                    .fg(palette().text)
                    .add_modifier(Modifier::BOLD),
            ),
            Line::from(""),
            muted(hint),
        ])
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: false }),
        inner,
    );
}

pub(super) fn draw_line(frame: &mut Frame, area: Rect, line: &Line<'_>, base: Style) {
    if area.is_empty() {
        return;
    }
    sanitize_wide_boundary(frame, area);
    let style = base.patch(line.style);
    let buffer = frame.buffer_mut();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let cell = &mut buffer[(x, y)];
            cell.reset();
            cell.set_style(style);
        }
    }
    let mut x = area.x;
    if let Some(alignment @ (Alignment::Center | Alignment::Right)) = line.alignment {
        let line_width = line
            .spans
            .iter()
            .map(|span| text_width(&span.content))
            .sum();
        let padding = usize::from(area.width).saturating_sub(line_width) as u16;
        x += if alignment == Alignment::Center {
            padding / 2
        } else {
            padding
        };
    }
    for span in &line.spans {
        let span_style = style.patch(span.style);
        for grapheme in span.content.graphemes(true) {
            if grapheme == "\t" {
                let spaces = 4u16.min(area.right().saturating_sub(x));
                if spaces == 0 {
                    return;
                }
                for col in x..x + spaces {
                    let cell = &mut buffer[(col, area.y)];
                    cell.reset();
                    cell.set_symbol(" ").set_style(span_style);
                }
                x += spaces;
                continue;
            }
            let width = grapheme_width(grapheme) as u16;
            if width == 0 {
                continue;
            }
            if width > area.right().saturating_sub(x) {
                return;
            }
            let cell = &mut buffer[(x, area.y)];
            cell.set_symbol(grapheme).set_style(span_style);
            // Skip continuation cells even when replacing old text. A write
            // into the second cell can erase a wide emoji or VS16 sequence.
            use ratatui::buffer::CellWidth;
            if grapheme.contains('\u{fe0f}') || width != grapheme.cell_width() {
                cell.set_diff_option(CellDiffOption::ForcedWidth(
                    std::num::NonZeroU16::new(width).unwrap(),
                ));
            }
            for trailing in x + 1..x + width {
                let cell = &mut buffer[(trailing, area.y)];
                cell.reset();
                cell.set_style(span_style);
            }
            x += width;
        }
    }
}

pub(super) fn format_duration(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub(super) fn selected_line(
    value: &str,
    row: crate::text::Row,
    range: Option<std::ops::Range<usize>>,
    prefix: &str,
) -> Line<'static> {
    let mut spans = vec![Span::raw(prefix.to_owned())];
    let start = range
        .as_ref()
        .map_or(row.end, |r| r.start.clamp(row.start, row.end));
    let end = range
        .as_ref()
        .map_or(row.end, |r| r.end.clamp(row.start, row.end));
    spans.push(Span::raw(value[row.start..start].to_owned()));
    if start < end {
        spans.push(Span::styled(
            value[start..end].to_owned(),
            palette().primary(),
        ));
    }
    spans.push(Span::raw(value[end..row.end].to_owned()));
    Line::from(spans)
}

pub(super) fn editor(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    kind: Editor,
    value: &str,
    position: usize,
    masked: bool,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let position = crate::text::cursor(value, position);
    let width = usize::from(area.width.saturating_sub(1)).max(1);
    let rows = if masked {
        // Secrets are mapped by grapheme, never by their encoded byte length.
        let indices: Vec<_> = value
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(value.len()))
            .collect();
        indices[..indices.len() - 1]
            .chunks(width)
            .enumerate()
            .map(|(row, chunk)| crate::text::Row {
                start: chunk[0],
                end: indices[row * width + chunk.len()],
            })
            .collect::<Vec<_>>()
    } else {
        crate::text::rows(value, width)
    };
    let rows = if rows.is_empty() {
        vec![crate::text::Row { start: 0, end: 0 }]
    } else {
        rows
    };
    let cursor_row = rows
        .iter()
        .rposition(|row| row.start <= position)
        .unwrap_or(0);
    let start = cursor_row.saturating_sub(usize::from(area.height) - 1);
    for (y, row) in rows
        .iter()
        .enumerate()
        .skip(start)
        .take(usize::from(area.height))
    {
        let cursor_end = crate::text::row_cursor_end(value, &rows, y);
        let y = area.y + (y - start) as u16;
        let line_area = Rect::new(area.x, y, area.width, 1);
        let shown = if masked {
            "•".repeat(value[row.start..row.end].graphemes(true).count())
        } else {
            value[row.start..row.end].to_owned()
        };
        let line = if kind == Editor::Composer {
            selected_line(value, *row, selection::range(app, Source::Composer), "")
        } else {
            Line::raw(shown)
        };
        draw_line(frame, line_area, &line, Style::default());
        app.hit_targets.push((
            line_area,
            Target::TextRow(TextRowHit {
                source: RowSource::Editor(kind),
                start: row.start,
                end: row.end,
                cursor_end,
                masked,
            }),
        ));
    }
    let overlay_editor = matches!(
        kind,
        Editor::AttachmentPath
            | Editor::AttachmentCaption
            | Editor::StickerSearch
            | Editor::QuickSwitch
            | Editor::Proxy(_)
    );
    let focused = match kind {
        Editor::AttachmentPath => app
            .attachments
            .as_ref()
            .is_some_and(|p| p.focus == crate::attachments::Focus::Path),
        Editor::AttachmentCaption => app
            .attachments
            .as_ref()
            .is_some_and(|p| p.focus == crate::attachments::Focus::Caption),
        Editor::StickerSearch => app.sticker_panel.search_focus,
        Editor::QuickSwitch => app.quick_switcher.is_some(),
        Editor::Proxy(index) => {
            app.proxy.open
                && app
                    .proxy
                    .form
                    .as_ref()
                    .is_some_and(|form| form.field == index)
        }
        Editor::Composer => app.composer_focus && app.input_mode != InputMode::Off,
        Editor::Auth(index) => app
            .auth
            .setup
            .as_ref()
            .is_none_or(|form| form.focused == index),
    };
    if focused && (!app.has_overlay() || overlay_editor) {
        let row = rows[cursor_row];
        let prefix = &value[row.start..position.min(row.end)];
        let x = if masked {
            prefix.graphemes(true).count()
        } else {
            text_width(prefix)
        };
        frame.set_cursor_position((
            area.x + (x as u16).min(area.width - 1),
            area.y + (cursor_row - start) as u16,
        ));
    }
}

#[cfg(test)]
pub(super) fn wrap_text(text: &str, width: usize) -> Vec<String> {
    crate::text::rows(text, width)
        .into_iter()
        .map(|row| text[row.start..row.end].to_owned())
        .collect()
}

pub(super) fn scrolling_text(
    frame: &mut Frame,
    app: &mut App,
    lines: Vec<Line<'static>>,
    area: Rect,
    pane: Pane,
) {
    let visible = usize::from(area.height);
    let docked = pane == Pane::ChatInfo;
    if !docked {
        app.modal_visible = visible.max(1);
    }
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let has_scroll = area.width >= 4 && paragraph.line_count(area.width) > visible;
    let text_area = Rect {
        width: area.width - u16::from(has_scroll),
        ..area
    };
    let max_scroll = u16::try_from(
        paragraph
            .line_count(text_area.width)
            .saturating_sub(visible),
    )
    .unwrap_or(u16::MAX);
    let scroll = if docked {
        &mut app.info_scroll
    } else {
        &mut app.modal_scroll
    };
    *scroll = (*scroll).min(max_scroll);
    let scroll = *scroll;
    frame.render_widget(paragraph.scroll((scroll, 0)), text_area);
    if has_scroll {
        scrollbar(
            frame,
            app,
            area,
            pane,
            usize::from(scroll),
            usize::from(max_scroll),
        );
    }
}

#[cfg(test)]
mod tab_tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend, style::Color};

    #[test]
    fn draw_line_expands_tab_to_four_ordinary_space_cells() {
        let backend = TestBackend::new(10, 1);
        let mut terminal = Terminal::new(backend).unwrap();
        let style = Style::default().bg(Color::Blue);
        terminal
            .draw(|frame| {
                draw_line(frame, frame.area(), &Line::raw("a\tb"), style);
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        assert_eq!(buf[(0, 0)].symbol(), "a");
        for col in 1..=4 {
            assert_eq!(buf[(col, 0)].symbol(), " ");
            assert_eq!(buf[(col, 0)].bg, Color::Blue);
            assert_eq!(buf[(col, 0)].diff_option, CellDiffOption::None);
        }
        assert_eq!(buf[(5, 0)].symbol(), "b");
    }
}
