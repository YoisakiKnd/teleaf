use super::*;

pub fn scroll_timeline(app: &mut App, delta: isize) -> bool {
    set_timeline_top(
        app,
        app.timeline_top
            .saturating_add_signed(delta)
            .min(app.timeline_max),
    )
}

pub fn set_timeline_top(app: &mut App, top: usize) -> bool {
    let top = top.min(app.timeline_max);
    if top == app.timeline_top {
        return false;
    }
    app.timeline_top = top;
    anchor_at(app, top);
    true
}

pub(super) fn anchor_at(app: &mut App, top: usize) {
    if top >= app.timeline_max {
        app.timeline_anchor = None;
        app.pending_messages = 0;
        return;
    }
    let mut offset = top;
    for &(id, height) in &app.timeline_rows {
        if offset < height {
            app.timeline_anchor = Some((id, offset));
            return;
        }
        offset -= height;
    }
    app.timeline_anchor = None;
}

pub(super) fn styled_message_line(
    value: &str,
    row: Row,
    selection: Option<std::ops::Range<usize>>,
    prefix: &str,
    entities: &[TextEntity],
    reveal_spoiler: bool,
    search_query: Option<&str>,
) -> Line<'static> {
    if entities.is_empty() && search_query.is_none() {
        return selected_line(value, row, selection, prefix);
    }
    let slice = &value[row.start..row.end];
    let mut search_ranges = Vec::new();
    if let Some(query) = search_query.filter(|q| !q.is_empty()) {
        let lower_slice = slice.to_lowercase();
        let lower_query = query.to_lowercase();
        if lower_slice.len() == slice.len() {
            search_ranges.extend(
                lower_slice
                    .match_indices(&lower_query)
                    .map(|(i, text)| row.start + i..row.start + i + text.len()),
            );
        }
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    let overlaps = |range: &std::ops::Range<usize>, a, b| range.start < b && range.end > a;
    for (offset, grapheme) in slice.grapheme_indices(true) {
        let a = row.start + offset;
        let b = a + grapheme.len();
        let in_selection = selection
            .as_ref()
            .is_some_and(|range| overlaps(range, a, b));
        let in_search = search_ranges.iter().any(|range| overlaps(range, a, b));
        let mut style = Style::default();
        let mut hidden_spoiler = false;
        for entity in entities
            .iter()
            .filter(|entity| entity.start < b && entity.end > a)
        {
            style = match entity.kind {
                EntityKind::Bold => style.add_modifier(Modifier::BOLD),
                EntityKind::Italic => style.add_modifier(Modifier::ITALIC),
                EntityKind::Underline => style.add_modifier(Modifier::UNDERLINED),
                EntityKind::Code | EntityKind::Pre(_) => {
                    style.fg(palette().incoming).bg(palette().surface)
                }
                EntityKind::BlockQuote | EntityKind::ExpandableBlockQuote => {
                    style.fg(palette().muted)
                }
                EntityKind::Strike => style.add_modifier(Modifier::CROSSED_OUT),
                EntityKind::Spoiler if reveal_spoiler => style.bg(palette().surface),
                EntityKind::Spoiler => {
                    hidden_spoiler = true;
                    style.fg(palette().muted)
                }
                EntityKind::Url | EntityKind::TextUrl(_) => style
                    .fg(palette().incoming)
                    .add_modifier(Modifier::UNDERLINED),
                EntityKind::CustomEmoji(_) => style,
                EntityKind::Mention
                | EntityKind::MentionName(_)
                | EntityKind::MediaTimestamp(_) => style.fg(palette().accent),
                EntityKind::BotCommand => style.fg(palette().accent).add_modifier(Modifier::BOLD),
                EntityKind::Hashtag => style.fg(palette().incoming).add_modifier(Modifier::BOLD),
                EntityKind::Cashtag => style.fg(palette().accent).add_modifier(Modifier::ITALIC),
                EntityKind::EmailAddress => style
                    .fg(palette().accent)
                    .add_modifier(Modifier::UNDERLINED),
                EntityKind::PhoneNumber => {
                    style.fg(palette().incoming).add_modifier(Modifier::ITALIC)
                }
            };
        }
        if in_search {
            style = style
                .fg(palette().accent)
                .bg(palette().selected)
                .add_modifier(Modifier::BOLD);
        }
        if in_selection {
            style = palette().primary();
        }
        let span: &mut Span<'_> =
            if let Some(last) = spans.last_mut().filter(|span| span.style == style) {
                last
            } else {
                spans.push(Span::styled(String::new(), style));
                spans.last_mut().unwrap()
            };
        let text = span.content.to_mut();
        if hidden_spoiler {
            text.extend(std::iter::repeat_n('░', grapheme_width(grapheme)));
        } else {
            text.push_str(grapheme);
        }
    }
    spans.insert(0, Span::raw(prefix.to_owned()));
    Line::from(spans)
}

pub(super) fn sidebar_width(total: u16) -> u16 {
    (total / 4).clamp(22, 28)
}

pub(super) fn chat_column(app: &App, area: Rect) -> Rect {
    let wide = area.width >= 78;
    let show_sidebar = wide && (!app.sidebar_hidden || app.store.active_chat.is_none());
    let inline_info = app.show_chat_info && area.width >= 120 && app.store.active_chat.is_some();
    if !show_sidebar && !inline_info {
        return area;
    }
    if show_sidebar && inline_info {
        let column = Layout::horizontal([
            Constraint::Length(sidebar_width(area.width)),
            Constraint::Min(1),
            Constraint::Length(28),
        ])
        .split(area)[1];
        Rect {
            width: column.width - 1,
            ..column
        }
    } else if show_sidebar {
        Layout::horizontal([
            Constraint::Length(sidebar_width(area.width)),
            Constraint::Min(1),
        ])
        .split(area)[1]
    } else {
        let column =
            Layout::horizontal([Constraint::Min(1), Constraint::Length(28)]).split(area)[0];
        Rect {
            width: column.width - 1,
            ..column
        }
    }
}

pub(super) fn chat_page(frame: &mut Frame, app: &mut App, area: Rect) {
    let wide = area.width >= 78;
    let inline_info = app.show_chat_info && area.width >= 120 && app.store.active_chat.is_some();
    app.chat_info_modal = !inline_info;
    let show_chat = if wide {
        !app.sidebar_hidden || !app.focus_messages || app.store.active_chat.is_none()
    } else {
        !app.focus_messages || app.store.active_chat.is_none()
    };
    let columns = if show_chat && wide && inline_info {
        Layout::horizontal([
            Constraint::Length(sidebar_width(area.width)),
            Constraint::Min(1),
            Constraint::Length(28),
        ])
        .split(area)
    } else if show_chat && wide {
        Layout::horizontal([
            Constraint::Length(sidebar_width(area.width)),
            Constraint::Min(1),
        ])
        .split(area)
    } else if !show_chat && inline_info {
        Layout::horizontal([Constraint::Min(1), Constraint::Length(28)]).split(area)
    } else {
        Layout::horizontal([Constraint::Percentage(100), Constraint::Length(0)]).split(area)
    };
    if show_chat {
        chat_list(frame, app, columns[0], !app.focus_messages, true);
    }
    if wide || !show_chat {
        let message_area = if show_chat && wide {
            columns[1]
        } else {
            columns[0]
        };
        let chrome_width = message_area.width - u16::from(inline_info);
        let ch = composer_height(app, chrome_width, message_area.height);
        if inline_info {
            frame.render_widget(
                Block::new()
                    .borders(Borders::RIGHT)
                    .border_style(Style::default().fg(palette().border)),
                message_area,
            );
        }
        let popup = app.composer_popup();
        let extra = assist_height(
            app,
            message_area.height.saturating_sub(ch + 3),
            popup.as_ref(),
        );
        let rows = Layout::vertical([
            Constraint::Min(3),
            Constraint::Length(extra),
            Constraint::Length(ch),
        ])
        .split(message_area);
        let base_title = app
            .store
            .active_chat
            .map(|id| app.store.chat_title(id))
            .unwrap_or_else(|| "消息".into());
        let active_chat_ref = app.store.active_chat.and_then(|id| app.store.chat(id));
        let is_forum = active_chat_ref.is_some_and(|c| c.is_forum);
        let active_topic_name = active_chat_ref
            .and_then(|c| c.active_topic.as_ref())
            .map(|(_, name)| name.clone());
        let status = active_chat_ref.map_or(crate::store::UserStatus::Unknown, |chat| {
            app.store.chat_status(chat)
        });
        let now = crate::store::unix_now();
        let subtitle =
            active_chat_ref.map_or_else(String::new, |chat| app.store.chat_status_label(chat, now));
        let normal_title = !app.show_search
            && app.active_thread.is_none()
            && active_topic_name.is_none()
            && !(app.history_loading && rows[0].width >= 32);
        crate::track_presence(&mut app.presence_deadline, status);
        let online_title = normal_title && status.is_online(now);
        let title = if app.show_search {
            format!(
                "{}搜索 · {}「{}」· {} 条",
                if app.search_has_more() {
                    "g 加载更多 · "
                } else {
                    ""
                },
                app.parity.filter.label(),
                app.search_query,
                app.store.search_results.len()
            )
        } else if let Some(thread) = &app.active_thread {
            format!("评论串 · {}", thread.title)
        } else if let Some(topic) = &active_topic_name {
            format!("{base_title} · #{topic}")
        } else if app.history_loading && rows[0].width >= 32 {
            format!("{base_title} · 加载中…")
        } else if !subtitle.is_empty() && !online_title {
            format!("{base_title} · {subtitle}")
        } else {
            base_title
        };
        let show_sidebar_btn = wide && chrome_width >= 34 && app.store.active_chat.is_some();
        let sidebar_btn_w = if show_sidebar_btn { 4 } else { 0 };
        let show_topic_btn = rows[0].width >= 44 && is_forum && app.active_thread.is_none();
        let show_info_btn = rows[0].width >= 38 && app.store.active_chat.is_some();
        let show_search_btn = rows[0].width >= 26;
        let slot = if chrome_width >= 38 { 7 } else { 6 };
        let control_width = slot
            * (1 + u16::from(show_search_btn)
                + u16::from(show_info_btn)
                + u16::from(show_topic_btn));
        let focused_timeline = app.focus_messages && app.input_mode == InputMode::Off;
        let budget =
            usize::from(chrome_width.saturating_sub(
                sidebar_btn_w + control_width + 1 + u16::from(focused_timeline) * 2,
            ));
        let prefix = if focused_timeline { "▸ " } else { "" };
        let title = if online_title && budget > 11 {
            Line::from(vec![
                Span::raw(format!(
                    "{prefix}{} · ",
                    crate::text::ellipsize(&title, budget - 10)
                )),
                Span::styled(subtitle, Style::default().fg(palette().accent)),
            ])
        } else {
            Line::from(format!(
                "{prefix}{}",
                crate::text::ellipsize(&title, budget)
            ))
        };
        let header = Rect::new(rows[0].x, rows[0].y, chrome_width, 1);
        let title_rect = Rect::new(
            header.x + sidebar_btn_w,
            header.y,
            header.width.saturating_sub(sidebar_btn_w),
            1,
        );
        draw_line(
            frame,
            title_rect,
            &title,
            palette()
                .surface_base()
                .fg(if focused_timeline {
                    palette().accent
                } else {
                    palette().text
                })
                .add_modifier(Modifier::BOLD),
        );
        let search = app.input_mode == InputMode::Search;
        let inset = 1 + u16::from(search);
        let inner = Rect::new(
            header.x,
            header.y + inset,
            rows[0].width,
            rows[0].height.saturating_sub(inset),
        );
        app.hit_targets
            .push((rows[0], Target::Panel(Pane::Timeline)));
        if show_sidebar_btn {
            button(
                frame,
                app,
                Rect::new(header.x, header.y, 4, 1),
                if app.sidebar_hidden { "[▷]" } else { "[◁]" },
                Action::ToggleSidebar,
            );
        }

        let controls = Layout::horizontal([
            Constraint::Min(0),
            Constraint::Length(if show_topic_btn { slot } else { 0 }),
            Constraint::Length(if show_search_btn { slot } else { 0 }),
            Constraint::Length(if show_info_btn { slot } else { 0 }),
            Constraint::Length(slot),
        ])
        .split(header);
        if show_topic_btn {
            button(
                frame,
                app,
                controls[1],
                if active_topic_name.is_some() {
                    "[全部]"
                } else {
                    "[话题]"
                },
                if active_topic_name.is_some() {
                    Action::ExitTopic
                } else {
                    Action::Topics
                },
            );
        }
        if show_search_btn {
            let (label, action) = if app.show_search {
                ("[返回]", Action::ClearSearch)
            } else if app.active_thread.is_some() {
                ("[返回]", Action::ExitThread)
            } else {
                ("[搜索]", Action::Search)
            };
            button(frame, app, controls[2], label, action);
        }
        if show_info_btn {
            button(frame, app, controls[3], "[详情]", Action::ChatInfo);
        }
        button(frame, app, controls[4], "[更多]", Action::ChatMenu);
        if search {
            search_bar(
                frame,
                app,
                Rect {
                    y: header.y + 1,
                    ..header
                },
            );
        }
        if app.store.active_chat.is_none() {
            empty(frame, inner, "选择一个会话", "在左侧选择后按 Enter 打开");
        } else {
            message_list(frame, app, inner);
        }
        assist(
            frame,
            app,
            Rect {
                width: chrome_width,
                ..rows[1]
            },
            popup.as_ref(),
        );
        let bottom = Rect {
            width: chrome_width,
            ..rows[2]
        };
        if !app.multi_select.is_empty() {
            multi_select_bar(frame, app, bottom);
        } else {
            composer(frame, app, bottom);
        }
    }
    if inline_info {
        let col = columns[columns.len() - 1];
        let inner = Rect::new(col.x, col.y + 1, col.width, col.height - 1);
        draw_line(
            frame,
            Rect::new(col.x, col.y, col.width, 1),
            &Line::raw(" 会话详情"),
            palette().surface_base(),
        );
        button(
            frame,
            app,
            Rect::new(col.right().saturating_sub(5), col.y, 3, 1),
            "[×]",
            Action::ChatInfo,
        );
        chat_info_body(frame, app, inner);
    }
}

pub(super) fn message_body(message: &Message) -> &str {
    let Some(media) = &message.media else {
        return &message.text;
    };
    if message.info.media_placeholder && has_media_card(message) {
        return "";
    }
    let prefix = match media.kind {
        MediaKind::Photo => "[图片]",
        MediaKind::Animation => "[GIF]",
        MediaKind::Sticker if message.text.starts_with("[贴纸]") => return "",
        MediaKind::Sticker => return &message.text,
        MediaKind::Document if message.text.starts_with("[音频]") => "[音频]",
        MediaKind::Document => "[文件]",
        MediaKind::Audio => "[音频]",
        MediaKind::Video => "[视频]",
        MediaKind::VideoNote => "[圆形视频]",
        MediaKind::Voice => "[语音消息]",
    };
    message
        .text
        .strip_prefix(prefix)
        .map_or(&message.text, |text| text.strip_prefix(' ').unwrap_or(text))
}

pub(super) fn album_captions(group: &[Message]) -> impl Iterator<Item = (&Message, &str)> {
    let mut seen = std::collections::HashSet::new();
    group.iter().filter_map(move |message| {
        let text = message_body(message);
        (!text.is_empty() && seen.insert(text)).then_some((message, text))
    })
}

pub(super) fn inline_media(message: &Message) -> Option<&MediaRef> {
    message.media.as_ref().filter(|media| {
        media.kind.is_inline_image()
            || (matches!(media.kind, MediaKind::Video | MediaKind::VideoNote)
                && media.detail.is_some())
    })
}

pub(super) fn has_media_card(message: &Message) -> bool {
    message.info.extras().media_meta.is_some()
        && message.media.as_ref().is_some_and(|media| {
            matches!(
                media.kind,
                MediaKind::Document
                    | MediaKind::Audio
                    | MediaKind::Video
                    | MediaKind::VideoNote
                    | MediaKind::Voice
            )
        })
}

pub(super) fn message_body_rows<'a>(
    message: &'a Message,
    body: &str,
    width: usize,
    mut visit: impl FnMut(Row, Option<&'a EntityKind>, bool),
) {
    if body.is_empty() {
        return;
    }
    let body_offset = message.text.len() - body.len();
    let blocks = message.info.extras().entities.iter().filter(|entity| {
        matches!(
            entity.kind,
            EntityKind::Pre(_) | EntityKind::BlockQuote | EntityKind::ExpandableBlockQuote
        )
    });
    let mut start = body_offset;
    for logical_line in body
        .split_inclusive('\n')
        .chain(body.ends_with('\n').then_some(""))
    {
        let content = logical_line.strip_suffix('\n').unwrap_or(logical_line);
        let content = content.strip_suffix('\r').unwrap_or(content);
        let end = start + content.len();
        let block = blocks.clone().find(|entity| {
            entity.start <= end && entity.end > start && (entity.start < end || content.is_empty())
        });
        if let Some(entity) = block
            && matches!(&entity.kind, EntityKind::Pre(language) if !language.is_empty())
            && entity.start >= start
        {
            visit(Row { start, end: start }, Some(&entity.kind), true);
        }
        let line_width = width.saturating_sub(2 * usize::from(block.is_some()));
        text::scan_rows(content, line_width, |row| {
            visit(
                Row {
                    start: start + row.start,
                    end: start + row.end,
                },
                block.map(|entity| &entity.kind),
                false,
            );
        });
        start += logical_line.len();
    }
}

pub(super) fn message_body_height(message: &Message, body: &str, width: usize) -> usize {
    if body.is_empty() {
        0
    } else if !message.info.extras().entities.iter().any(|entity| {
        matches!(
            entity.kind,
            EntityKind::Pre(_) | EntityKind::BlockQuote | EntityKind::ExpandableBlockQuote
        )
    }) {
        text::row_count(body, width)
    } else {
        let mut height = 0;
        message_body_rows(message, body, width, |_, _, _| height += 1);
        height
    }
}

struct TimelineLines {
    visible: Vec<Line<'static>>,
    next: usize,
    viewport: std::ops::Range<usize>,
}

impl TimelineLines {
    fn push(&mut self, line: Line<'static>) {
        if self.viewport.contains(&self.next) {
            self.visible.push(line);
        }
        self.next += 1;
    }

    fn blank(&mut self, height: usize) {
        let begin = self.next.max(self.viewport.start);
        let end = (self.next + height).min(self.viewport.end);
        self.visible.extend((begin..end).map(|_| Line::default()));
        self.next += height;
    }
}

fn append_message_body(
    lines: &mut TimelineLines,
    message: &Message,
    body: &str,
    app: &App,
    area: Rect,
    targets: &mut Vec<(Rect, Target)>,
) {
    let width = area.width.saturating_sub(3).max(1);
    let source = Source::Message(message.id);
    let selection = selection::range(app, source);
    let search =
        (app.show_search && !app.search_query.is_empty()).then_some(app.search_query.as_str());
    message_body_rows(
        message,
        body,
        usize::from(width),
        |row, block, language_header| {
            if !lines.viewport.contains(&lines.next) {
                lines.next += 1;
                return;
            }
            let y = area.y + (lines.next - lines.viewport.start) as u16;
            let quote_style = palette().muted_style();
            let code_style = Style::default()
                .fg(palette().incoming)
                .bg(palette().surface);
            let mut line =
                if let Some(EntityKind::Pre(language)) = block.filter(|_| language_header) {
                    Line::from(vec![
                        Span::raw("  "),
                        Span::styled("┃ ", code_style),
                        Span::styled(
                            text::ellipsize(language, usize::from(width.saturating_sub(2))),
                            code_style.add_modifier(Modifier::BOLD),
                        ),
                    ])
                } else {
                    let mut line = styled_message_line(
                        &message.text,
                        row,
                        selection.clone(),
                        "  ",
                        &message.info.extras().entities,
                        app.revealed_spoilers.contains(&message.id),
                        search,
                    );
                    if block.is_some() {
                        let style = if matches!(block, Some(EntityKind::Pre(_))) {
                            code_style
                        } else {
                            quote_style
                        };
                        line.spans.insert(1, Span::styled("┃ ", style));
                    }
                    let inset = 2 * u16::from(block.is_some());
                    let row_area = Rect::new(area.x + 2 + inset, y, width.saturating_sub(inset), 1);
                    targets.push((
                        row_area,
                        Target::TextRow(TextRowHit {
                            source: RowSource::Message(message.id),
                            start: row.start,
                            end: row.end,
                            cursor_end: row.end,
                            masked: false,
                        }),
                    ));
                    line
                };
            if matches!(block, Some(EntityKind::Pre(_))) {
                let used = line
                    .spans
                    .iter()
                    .map(|span| text_width(&span.content))
                    .sum();
                line.spans.push(Span::styled(
                    " ".repeat((usize::from(width) + 2).saturating_sub(used)),
                    code_style,
                ));
            }
            lines.push(line);
        },
    );
}

pub(super) fn inline_label(button: &crate::store::InlineButton, width: u16) -> String {
    let label = button.text.replace(['\r', '\n', '\t'], " ");
    let width = usize::from(width);
    if matches!(button.kind, crate::store::InlineButtonKind::Url(_)) {
        let suffix = if width >= 3 { " ↗" } else { "↗" };
        return format!(
            "{}{suffix}",
            text::ellipsize(&label, width.saturating_sub(text_width(suffix)))
        );
    }
    text::ellipsize(&label, width)
}

pub(super) fn album_strip(
    group: &[Message],
    current: usize,
    checked: &[i64],
    width: u16,
    row: Option<Rect>,
    targets: &mut Vec<(Rect, Target)>,
) -> Line<'static> {
    let mut spans = vec![Span::raw("  ")];
    let item_width = group.len().ilog10() as u16 + 3;
    let hint = if width >= 45 {
        "h/l 切图 · v 大图 · E 保存"
    } else if width >= 26 {
        "h/l 切图"
    } else {
        "h/l"
    };
    let max_items =
        usize::from(width.saturating_sub(text_width(hint) as u16 + 1) / (item_width + 1)).max(1);
    let start = current.saturating_add(1).saturating_sub(max_items);
    let end = (start + max_items).min(group.len());
    let mut x = 0;
    for (index, message) in group.iter().enumerate().take(end).skip(start) {
        let label = format!("{:^w$}", index + 1, w = usize::from(item_width));
        let mut style = if index == current {
            palette().primary()
        } else {
            palette().surface_base().fg(palette().incoming)
        };
        if checked.contains(&message.id) {
            style = style.add_modifier(Modifier::UNDERLINED);
        }
        spans.push(Span::styled(label, style));
        if let Some(row) = row {
            targets.push((
                Rect::new(row.x + x, row.y, item_width, 1),
                Target::AlbumItem(message.id),
            ));
        }
        spans.push(Span::raw(" "));
        x += item_width + 1;
    }
    let label = if start > 0 || end < group.len() {
        format!("… {hint}")
    } else {
        hint.to_owned()
    };
    spans.push(Span::styled(
        text::ellipsize(&label, usize::from(width.saturating_sub(x))),
        palette().muted_style(),
    ));
    Line::from(spans)
}

fn follows(previous: &Message, next: &Message) -> bool {
    previous.outgoing == next.outgoing
        && previous.sender == next.sender
        && previous.author_signature == next.author_signature
        && previous.info.timestamp > 0
        && next.info.timestamp >= previous.info.timestamp
        && next.info.timestamp - previous.info.timestamp <= 300
        && [previous, next].iter().all(|m| {
            !m.info.is_service
                && m.info.media_album_id == 0
                && m.info.extras().reply.is_none()
                && m.info.extras().forwarded_from.is_none()
                && matches!(m.info.sending, crate::store::Sending::Sent)
        })
        && (!message_body(next).is_empty() || inline_media(next).is_some() || has_media_card(next))
}

fn sender_color(app: &App, m: &Message, label: &str) -> ratatui::style::Color {
    use crate::store::{ChatPeer, Sender};
    if m.outgoing {
        return palette().accent;
    }
    let group = app
        .store
        .active_chat
        .and_then(|id| app.store.chat(id))
        .is_some_and(|c| {
            matches!(
                c.peer,
                Some(ChatPeer::BasicGroup(_) | ChatPeer::Supergroup(_))
            ) && !c.is_channel
        });
    if !group {
        return palette().incoming;
    }
    let hash = match m.sender {
        Some(Sender::User(id) | Sender::Chat(id)) => id.unsigned_abs(),
        None => label.bytes().fold(0u64, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(byte.into())
        }),
    };
    palette().senders[(hash % 6) as usize]
}

pub(super) fn message_list(frame: &mut Frame, app: &mut App, area: Rect) {
    app.visible_media.clear();
    let pinned_banner =
        (!app.show_search && app.collapsed_pin_chat != app.store.active_chat && area.height >= 7)
            .then(|| {
                app.store
                    .active_chat
                    .and_then(|id| app.store.chat(id))
                    .and_then(|chat| chat.pinned_message.clone())
            })
            .flatten();
    let area = if let Some(pin) = pinned_banner {
        let banner_rect = Rect::new(
            area.x,
            area.y,
            area.width - u16::from(app.show_chat_info && !app.chat_info_modal),
            1,
        );
        frame
            .buffer_mut()
            .set_style(banner_rect, palette().surface_base());
        let dismiss_w = 3u16.min(banner_rect.width);
        let text_w = banner_rect.width.saturating_sub(dismiss_w + 1);
        let prefix = "★ 置顶：";
        let prefix_w = text_width(prefix);
        let body = crate::text::ellipsize(
            &excerpt(&pin.excerpt, usize::from(text_w).saturating_sub(prefix_w)),
            usize::from(text_w).saturating_sub(prefix_w),
        );
        let click_rect = Rect::new(banner_rect.x, banner_rect.y, text_w, 1);
        let banner_line = Line::from(vec![
            Span::styled(
                "★ ",
                Style::default()
                    .fg(palette().accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "置顶：",
                Style::default()
                    .fg(palette().accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(body, Style::default().fg(palette().text)),
        ]);
        draw_line(frame, click_rect, &banner_line, palette().surface_base());
        app.hit_targets
            .push((click_rect, Target::PinnedBanner(pin.id)));
        button(
            frame,
            app,
            Rect::new(
                banner_rect.right().saturating_sub(dismiss_w),
                banner_rect.y,
                dismiss_w,
                1,
            ),
            "[×]",
            Action::DismissPinBanner,
        );
        Rect::new(area.x, area.y + 1, area.width, area.height - 1)
    } else {
        area
    };
    if app.active_messages().is_empty() {
        empty(
            frame,
            area,
            if app.show_search {
                "没有找到消息"
            } else {
                "这里还没有消息"
            },
            if app.show_search {
                "换个关键词或按 Ctrl+F 切换媒体类型 · Esc 返回"
            } else {
                "i 写消息 · g 加载历史"
            },
        );
        app.timeline_rows.clear();
        app.timeline_top = 0;
        app.timeline_max = 0;
        return;
    }
    let width = area.width.saturating_sub(3).max(1);
    if app.timeline_width != width {
        app.timeline_width = width;
        app.timeline_heights.clear();
    }
    if app.timeline_heights.len() > 1024 {
        app.timeline_heights.clear();
    }
    let media_height = usize::from((width / 5).clamp(3, 8)).min(usize::from(area.height).max(1));
    let show_reply = width >= 32;
    let unread_count = app
        .store
        .active_chat
        .and_then(|id| app.store.chat(id))
        .map_or(0, |chat| chat.unread);
    let read_inbox = app
        .store
        .active_chat
        .and_then(|id| app.store.chat(id))
        .map_or(0, |chat| chat.read_inbox);
    let source = if app.show_search {
        &app.core.store.search_results
    } else {
        &app.core.store.messages
    };
    let unread_divider_id = if app.store.message_scope.is_none()
        && !app.show_search
        && unread_count > 0
        && (read_inbox > 0 || !app.demo)
    {
        source
            .iter()
            .find(|message| !message.outgoing && message.id > read_inbox)
            .map(|message| message.id)
    } else {
        None
    };
    app.timeline_rows.clear();
    let mut date_headers = std::collections::HashSet::new();
    let mut joined = std::collections::HashSet::new();
    let mut previous = None;
    let mut previous_date: Option<crate::calendar::Stamp> = None;
    let mut selected_row = None;
    let mut unread_row = None;
    let mut anchor_row = None;
    for group in source.chunk_by(Message::same_album) {
        let first = &group[0];
        let selected = group
            .iter()
            .find(|message| Some(message.id) == app.selected_message);
        if selected.is_some() {
            selected_row = Some(first.id);
        }
        if group
            .iter()
            .any(|message| Some(message.id) == unread_divider_id)
        {
            unread_row = Some(first.id);
        }
        if let Some((anchor, _)) = app.timeline_anchor
            && group.iter().any(|message| message.id == anchor)
        {
            anchor_row = Some(first.id);
        }
        if let Some(stamp) = first.info.stamp {
            if previous_date.is_none_or(|previous| !previous.same_date(stamp)) {
                date_headers.insert(first.id);
            }
            previous_date = Some(stamp);
        }
        let message = selected.unwrap_or(first);
        let base_height = |body_height| {
            body_height
                + 2
                + usize::from(message.info.extras().reply.is_some())
                + usize::from(message.info.extras().forwarded_from.is_some())
        };
        let height = if message.info.is_service {
            base_height(1) - 1
        } else if group.len() > 1 {
            let captions = album_captions(group)
                .map(|(caption, body)| message_body_height(caption, body, usize::from(width)))
                .sum();
            base_height(captions) + 1
        } else {
            *app.timeline_heights.entry(message.id).or_insert_with(|| {
                base_height(message_body_height(
                    message,
                    message_body(message),
                    usize::from(width),
                ))
            })
        };
        let details = message.poll().map_or(0, |p| {
            1 + p.options.len() + usize::from(!p.explanation.is_empty())
        }) + inline_media(message).map_or(0, |_| media_height)
            + usize::from(has_media_card(message))
            + message
                .info
                .extras()
                .link_preview
                .as_ref()
                .map_or(0, |lp| lp.row_count())
            + message.info.extras().inline_keyboard.len()
            + usize::from(message.info.can_get_thread && app.active_thread.is_none())
            + usize::from(!message.info.extras().reactions.is_empty());
        let dividers = usize::from(date_headers.contains(&first.id))
            + usize::from(unread_row == Some(first.id));
        let continuation = dividers == 0 && previous.is_some_and(|m| follows(m, first));
        if continuation {
            joined.insert(first.id);
            app.timeline_rows.last_mut().expect("preceding message").1 -= 1;
        }
        previous = Some(first);
        app.timeline_rows.push((
            first.id,
            height + details + dividers - usize::from(continuation),
        ));
    }
    let total: usize = app.timeline_rows.iter().map(|(_, height)| height).sum();
    app.timeline_max = total.saturating_sub(usize::from(area.height));
    let mut top = app.timeline_max;
    if let Some((anchor, offset)) = app.timeline_anchor {
        let anchor = anchor_row.unwrap_or(anchor);
        top = 0;
        let mut before = 0;
        for &(id, height) in &app.timeline_rows {
            if id == anchor {
                top = before + offset.min(height - 1);
                break;
            } else if !app.show_search && id > anchor {
                top = before;
                break;
            }
            before += height;
        }
    }
    if app.reveal_message {
        let mut before = 0;
        for &(id, height) in &app.timeline_rows {
            if Some(id) == selected_row {
                if before < top {
                    top = before;
                } else if before >= top + usize::from(area.height) {
                    top = (before + height.min(usize::from(area.height)))
                        .saturating_sub(usize::from(area.height));
                }
                break;
            }
            before += height;
        }
        app.reveal_message = false;
    }
    top = top.min(app.timeline_max);
    app.timeline_top = top;
    anchor_at(app, top);
    let source = app.active_messages();
    let mut before = 0;
    let mut visible = Vec::new();
    let mut text_targets = Vec::new();
    let mut read_ids = Vec::new();
    let mut visible_ids = Vec::new();
    let measure_reads = !app.demo && !app.show_search && !app.has_overlay();
    let navigation_bar =
        app.quote_back.is_some() || top < app.timeline_max || app.store.context_window;
    let readable_end = top + usize::from(area.height).saturating_sub(usize::from(navigation_bar));
    for (index, (group, &(_, height))) in source
        .chunk_by(Message::same_album)
        .zip(&app.timeline_rows)
        .enumerate()
    {
        let trailing_blank = !app
            .timeline_rows
            .get(index + 1)
            .is_some_and(|(id, _)| joined.contains(id));
        if before + height > top && before < top + usize::from(area.height) {
            visible_ids.extend(
                group
                    .iter()
                    .map(|m| m.id)
                    .take(100usize.saturating_sub(visible_ids.len())),
            );
            let first = &group[0];
            let active = group
                .iter()
                .position(|message| Some(message.id) == app.selected_message)
                .unwrap_or(0);
            let message = &group[active];
            let is_album = group.len() > 1;
            let label = app.store.sender_label(first);
            let color = sender_color(app, first, &label);
            let continuation = joined.contains(&first.id);
            let date_div = usize::from(date_headers.contains(&first.id));
            let unread_div = usize::from(unread_row == Some(first.id));
            let divider = date_div + unread_div;
            if measure_reads
                && before + divider < readable_end
                && before + height - usize::from(trailing_blank) > top
            {
                read_ids.extend(
                    group
                        .iter()
                        .filter(|item| {
                            !item.outgoing
                                && (app.store.message_scope.is_some() || item.id > read_inbox)
                        })
                        .map(|item| item.id),
                );
            }
            let is_selected = Some(message.id) == app.selected_message;
            let multi_active = !app.multi_select.is_empty();
            let multi_checked = multi_active && app.multi_select.contains(&message.id);
            let failed = matches!(message.info.sending, crate::store::Sending::Failed { .. });
            let controls_width = if multi_active {
                0
            } else if show_reply || message.retryable() {
                12
            } else {
                5
            };
            let raw_status = message.status_formatted(
                app.store
                    .active_chat
                    .and_then(|id| app.store.chat(id))
                    .map_or(0, |chat| chat.read_outbox),
                true,
            );
            let mut lines = TimelineLines {
                visible: Vec::new(),
                next: before,
                viewport: top..top + usize::from(area.height),
            };
            if date_div > 0 {
                let date = first.info.stamp.expect("date header").date();
                let date_line = if width >= 18 {
                    Line::from(vec![
                        Span::styled("── ", Style::default().fg(palette().border)),
                        Span::styled(date, palette().muted_style()),
                        Span::styled(" ──", Style::default().fg(palette().border)),
                    ])
                } else {
                    Line::styled(date, palette().muted_style())
                };
                lines.push(date_line.alignment(Alignment::Center));
            }
            if unread_div > 0 {
                let unread_label = format!("── {unread_count} 条未读消息 ──");
                lines.push(
                    Line::styled(
                        crate::text::ellipsize(&unread_label, usize::from(width)),
                        Style::default()
                            .fg(palette().accent)
                            .add_modifier(Modifier::BOLD),
                    )
                    .alignment(Alignment::Center),
                );
            }
            let status_style = if failed {
                Style::default().fg(palette().error)
            } else if is_selected {
                palette().muted_on_selection()
            } else {
                palette().muted_style()
            };
            if !continuation && !message.info.is_service {
                let album = if is_album {
                    format!("[相册 {}/{}] ", active + 1, group.len())
                } else {
                    String::new()
                };
                let budget = usize::from(width - controls_width);
                let status_budget = budget.saturating_sub(6);
                let status = if failed && text_width(&raw_status) > status_budget {
                    "⚠ 失败".into()
                } else {
                    text::ellipsize(&raw_status, status_budget)
                };
                let available = budget.saturating_sub(text_width(&status));
                let name = text::ellipsize(&format!("{album}{label}"), available.saturating_sub(1));
                let padding = available.saturating_sub(text_width(&name));
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        name,
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(" ".repeat(padding)),
                    Span::styled(status, status_style),
                ]));
            }
            if let Some(origin) = &message.info.extras().forwarded_from {
                let name = app.store.forward_label(origin);
                let label = format!("  ↳ 转发自 {}", name.replace(['\r', '\n'], " "));
                lines.push(Line::styled(
                    crate::text::ellipsize(&label, usize::from(width)),
                    if is_selected {
                        palette().muted_on_selection()
                    } else {
                        palette().muted_style()
                    },
                ));
            }
            if let Some(reply) = &message.info.extras().reply {
                let referenced = (Some(reply.chat_id) == app.store.active_chat)
                    .then(|| app.store.messages.iter().find(|m| m.id == reply.message_id))
                    .flatten();
                let excerpt_text = if referenced
                    .is_some_and(|m| m.has_spoiler() && !app.revealed_spoilers.contains(&m.id))
                {
                    "[剧透]"
                } else if !reply.excerpt.is_empty() {
                    reply.excerpt.as_str()
                } else {
                    referenced.map_or("原消息未加载", |m| m.text.as_str())
                };
                let reply_label = referenced
                    .map(|m| app.store.sender_label(m))
                    .unwrap_or_else(|| "引用".into());
                // "  │ " uses 4 columns while `width` only subtracts 2 left + 1 scrollbar.
                let quote_width = usize::from(width).saturating_sub(2);
                let label_prefix = format!("{reply_label}：");
                let label_w = text_width(label_prefix.as_str());
                let quote_muted = if is_selected {
                    palette().muted_on_selection()
                } else {
                    palette().muted_style()
                };
                let bar_color = if referenced.is_some() && !app.show_search {
                    palette().accent
                } else {
                    palette().border
                };
                let quote_line = if label_w + 2 <= quote_width {
                    Line::from(vec![
                        Span::styled("  │ ", Style::default().fg(bar_color)),
                        Span::styled(
                            label_prefix,
                            Style::default()
                                .fg(palette().text)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            crate::text::ellipsize(
                                &excerpt_text.replace(['\n', '\r'], " "),
                                quote_width.saturating_sub(label_w),
                            ),
                            quote_muted,
                        ),
                    ])
                } else {
                    Line::from(vec![
                        Span::styled("  │ ", Style::default().fg(bar_color)),
                        Span::styled(
                            crate::text::ellipsize(
                                &format!(
                                    "{label_prefix}{}",
                                    excerpt_text.replace(['\n', '\r'], " ")
                                ),
                                quote_width,
                            ),
                            quote_muted,
                        ),
                    ])
                };
                let quote_row = lines.next;
                lines.push(quote_line);
                if Some(reply.chat_id) == app.store.active_chat
                    && reply.message_id != 0
                    && !app.show_search
                    && quote_row >= top
                    && quote_row < top + usize::from(area.height)
                {
                    text_targets.push((
                        Rect::new(area.x + 2, area.y + (quote_row - top) as u16, width, 1),
                        if app.multi_select.is_empty() {
                            Target::ReferencedMessage(reply.message_id)
                        } else {
                            Target::Quote(message.id, reply.message_id)
                        },
                    ));
                }
            }
            if message.info.is_service {
                lines.push(
                    Line::styled(
                        text::ellipsize(&message.text, usize::from(width)),
                        status_style,
                    )
                    .alignment(Alignment::Center),
                );
            } else if !is_album {
                append_message_body(
                    &mut lines,
                    message,
                    message_body(message),
                    app,
                    area,
                    &mut text_targets,
                );
            }
            if let Some(p) = message.poll() {
                lines.push(Line::styled(format!("  {}", p.label()), status_style));
                for (i, o) in p.options.iter().enumerate() {
                    if lines.viewport.contains(&lines.next) {
                        text_targets.push((
                            Rect::new(area.x, area.y + (lines.next - top) as u16, width, 1),
                            Target::Command(Action::PollOption(message.id, i)),
                        ));
                    }
                    lines.push(Line::from(format!(
                        "  {}",
                        p.option_line(i, o.chosen, usize::from(width))
                    )));
                }
                if !p.explanation.is_empty() {
                    lines.push(Line::styled(
                        text::ellipsize(&format!("  解析：{}", p.explanation), usize::from(width)),
                        status_style,
                    ));
                }
            }
            let inline = inline_media(message);
            let media_start = lines.next;
            if inline.is_some() {
                if app.media_hidden(message) && media_height > 0 {
                    lines.push(Line::from("  [剧透媒体 · 按 v 揭示]"));
                    lines.blank(media_height - 1);
                } else {
                    lines.blank(media_height);
                }
            }
            if let (Some(media), Some(meta)) = (&message.media, &message.info.extras().media_meta)
                && matches!(
                    media.kind,
                    MediaKind::Document
                        | MediaKind::Audio
                        | MediaKind::Video
                        | MediaKind::VideoNote
                        | MediaKind::Voice
                )
            {
                let icon = match media.kind {
                    MediaKind::Voice => "▸ 语音",
                    MediaKind::Audio => "▸ 音乐",
                    MediaKind::Video => "▸ 视频",
                    MediaKind::VideoNote => "▸ 圆形视频",
                    _ => "▸ 文件",
                };
                let mut detail_parts = Vec::new();
                if !meta.file_name.is_empty() {
                    detail_parts.push(meta.file_name.clone());
                }
                if meta.duration_secs > 0 {
                    detail_parts.push(format_duration(meta.duration_secs));
                }
                if meta.size_bytes > 0 {
                    detail_parts.push(format_bytes(meta.size_bytes));
                }
                let (file_id, path) = media.detail_file();
                let progress = if app.media_hidden(message) {
                    "剧透媒体 · 按 v 揭示".into()
                } else if path.is_some() {
                    "已下载 · o 打开".into()
                } else if app.cancelling_large_file(file_id) {
                    "正在取消下载…".into()
                } else if app.failed_files.contains(&file_id) {
                    "下载失败 · 按 v 重试".into()
                } else if meta.downloading && meta.size_bytes > 0 {
                    let pct =
                        ((meta.downloaded_bytes.saturating_mul(100)) / meta.size_bytes).min(100);
                    let filled = (pct as usize * 8 / 100).min(8);
                    format!(
                        "{}{} {pct}% · v 取消",
                        "█".repeat(filled),
                        "░".repeat(8 - filled)
                    )
                } else if meta.downloading {
                    "正在下载… · v 取消".into()
                } else {
                    "按 v 下载".into()
                };
                detail_parts.push(progress);
                let card = format!("  {icon} · {}", detail_parts.join(" · "));
                let row = lines.next;
                if row >= top && row < readable_end {
                    text_targets.push((
                        Rect::new(area.x, area.y + (row - top) as u16, width, 1),
                        Target::Media(message.id),
                    ));
                }
                lines.push(Line::styled(
                    crate::text::ellipsize(&card, usize::from(width) + 2),
                    Style::default()
                        .fg(palette().incoming)
                        .bg(palette().surface),
                ));
            }
            if is_album {
                let rect = lines
                    .viewport
                    .contains(&lines.next)
                    .then(|| Rect::new(area.x + 2, area.y + (lines.next - top) as u16, width, 1));
                lines.push(album_strip(
                    group,
                    active,
                    &app.multi_select,
                    width,
                    rect,
                    &mut text_targets,
                ));
                for (caption, body) in album_captions(group) {
                    append_message_body(&mut lines, caption, body, app, area, &mut text_targets);
                }
            }
            if let Some(lp) = &message.info.extras().link_preview {
                let lp_width = usize::from(width.saturating_sub(2));
                let head = match (lp.site_name.is_empty(), lp.title.is_empty()) {
                    (false, false) => format!("{} · {}", lp.site_name, lp.title),
                    (false, true) => lp.site_name.clone(),
                    (true, false) => lp.title.clone(),
                    (true, true) => String::new(),
                };
                let accent = Style::default().fg(palette().accent);
                let link = Style::default()
                    .fg(palette().incoming)
                    .add_modifier(Modifier::UNDERLINED);
                let card_line = |label: &str, style| {
                    Line::from(vec![
                        Span::styled("  ┃ ", accent),
                        Span::styled(
                            text::ellipsize(&label.replace(['\r', '\n'], " "), lp_width),
                            style,
                        ),
                    ])
                };
                if !head.is_empty() {
                    lines.push(card_line(
                        &head,
                        Style::default()
                            .fg(palette().text)
                            .add_modifier(Modifier::BOLD),
                    ));
                }
                if !lp.description.is_empty() {
                    lines.push(card_line(
                        &lp.description,
                        if is_selected {
                            palette().muted_on_selection()
                        } else {
                            palette().muted_style()
                        },
                    ));
                }
                for (show, label, style, target) in [
                    (
                        lp.has_instant_view(),
                        "[阅读全文]".into(),
                        accent.bg(palette().surface),
                        Target::InstantViewLink(message.id),
                    ),
                    (
                        !lp.url.is_empty(),
                        format!("🔗 {}", lp.url),
                        link,
                        Target::PreviewLink(message.id),
                    ),
                ] {
                    if show {
                        if lines.viewport.contains(&lines.next) {
                            let label_width = text_width(&text::ellipsize(&label, lp_width)) as u16;
                            text_targets.push((
                                Rect::new(
                                    area.x + 4,
                                    area.y + (lines.next - top) as u16,
                                    label_width,
                                    1,
                                ),
                                target,
                            ));
                        }
                        lines.push(card_line(&label, style));
                    }
                }
            }
            let kb_width = message
                .info
                .extras()
                .inline_keyboard
                .iter()
                .map(|row| {
                    let max_cell = row
                        .iter()
                        .map(|button| {
                            let extra =
                                if matches!(button.kind, crate::store::InlineButtonKind::Url(_)) {
                                    2
                                } else {
                                    0
                                };
                            text_width(&button.text.replace(['\r', '\n', '\t'], " ")) + extra + 4
                        })
                        .max()
                        .unwrap_or(0);
                    let n = row.len().max(1);
                    (max_cell * n + n - 1).min(usize::from(width)) as u16
                })
                .max()
                .unwrap_or(0)
                .max(28.min(width))
                .min(width);
            for (r_idx, row) in message.info.extras().inline_keyboard.iter().enumerate() {
                let mut spans = vec![Span::raw("  ")];
                let mut x = area.x + 2;
                let n = row.len().max(1) as u16;
                let available = kb_width.saturating_sub(n - 1);
                for (c_idx, button) in row.iter().enumerate() {
                    let w = available / n + u16::from((c_idx as u16) < available % n);
                    if w == 0 {
                        break;
                    }
                    let target = Target::InlineButton(message.id, r_idx, c_idx);
                    let pressed = app
                        .mouse_press
                        .is_some_and(|(_, pressed)| pressed == target);
                    let style = if pressed {
                        palette().primary()
                    } else {
                        palette()
                            .surface_base()
                            .fg(palette().accent)
                            .add_modifier(Modifier::BOLD)
                    };
                    if w >= 6 {
                        let inner_w = w - 2;
                        let label = inline_label(button, inner_w.saturating_sub(2));
                        let spare = usize::from(inner_w).saturating_sub(text_width(&label));
                        let left_pad = (spare / 2).max(1);
                        let right_pad = spare.saturating_sub(left_pad);
                        let inner =
                            format!("{}{}{}", " ".repeat(left_pad), label, " ".repeat(right_pad));
                        let edge_style = if pressed {
                            style
                        } else {
                            palette().surface_base().fg(palette().border)
                        };
                        spans.push(Span::styled("[", edge_style));
                        spans.push(Span::styled(inner, style));
                        spans.push(Span::styled("]", edge_style));
                    } else {
                        let label = inline_label(button, w);
                        let spare = usize::from(w).saturating_sub(text_width(&label));
                        let label = format!(
                            "{}{}{}",
                            " ".repeat(spare / 2),
                            label,
                            " ".repeat(spare - spare / 2)
                        );
                        spans.push(Span::styled(label, style));
                    }
                    if lines.viewport.contains(&lines.next) {
                        text_targets.push((
                            Rect::new(x, area.y + (lines.next - top) as u16, w, 1),
                            target,
                        ));
                    }
                    x += w + 1;
                    spans.push(Span::raw(" "));
                }
                lines.push(Line::from(spans));
            }
            if message.info.can_get_thread && app.active_thread.is_none() {
                let c_row = lines.next;
                let pill = if message.info.reply_count > 0 {
                    format!(" 💬 {} 条评论 › ", message.info.reply_count)
                } else {
                    " 💬 评论 › ".to_owned()
                };
                let cw = text_width(pill.as_str()) as u16;
                if c_row >= top && c_row < top + usize::from(area.height) {
                    text_targets.push((
                        Rect::new(area.x + 2, area.y + (c_row - top) as u16, cw.min(width), 1),
                        Target::CommentThread(message.id),
                    ));
                }
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        pill,
                        Style::default()
                            .fg(palette().incoming)
                            .bg(palette().surface),
                    ),
                ]));
            }
            if !message.info.extras().reactions.is_empty() {
                let react_row = lines.next;
                let mut r_spans = vec![Span::raw("  ")];
                let mut rx = area.x + 2;
                let max_x = area.x + 2 + width;
                for (idx, r) in message.info.extras().reactions.iter().enumerate() {
                    let emoji = r
                        .custom_emoji_id
                        .and_then(|id| app.store.custom_emoji(id))
                        .unwrap_or(&r.emoji);
                    let pill = format!(" {emoji} {} ", r.count);
                    let pw = text_width(pill.as_str()) as u16;
                    let left = message.info.extras().reactions.len() - idx;
                    let reserve = if left > 1 {
                        1 + text_width(&format!(" +{} ", left - 1)) as u16
                    } else {
                        0
                    };
                    if pw.saturating_add(reserve) > max_x.saturating_sub(rx) {
                        r_spans.push(Span::styled(
                            format!(" +{left} "),
                            palette().surface_base().fg(palette().accent),
                        ));
                        break;
                    }
                    let style = if r.chosen {
                        palette()
                            .selection()
                            .fg(palette().accent)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        palette().muted_style().bg(palette().surface)
                    };
                    r_spans.push(Span::styled(pill, style));
                    if react_row >= top && react_row < top + usize::from(area.height) {
                        text_targets.push((
                            Rect::new(rx, area.y + (react_row - top) as u16, pw, 1),
                            Target::Reaction(message.id, idx),
                        ));
                    }
                    rx = rx.saturating_add(pw + 1);
                    r_spans.push(Span::raw(" "));
                }
                lines.push(Line::from(r_spans));
            }
            if trailing_blank {
                lines.push(Line::from(""));
            }
            let skip = top.saturating_sub(before);
            let y = area.y + before.saturating_sub(top) as u16;
            let h = (height - skip).min(usize::from(area.bottom() - y)) as u16;
            debug_assert_eq!(lines.next, before + height);
            let has_trailing_blank = trailing_blank && skip + usize::from(h) == height;
            let start = divider.saturating_sub(skip).min(usize::from(h)) as u16;
            let content = Rect::new(
                area.x,
                y + start,
                area.width - 1,
                h - start - u16::from(has_trailing_blank),
            );
            visible.push((
                message.id,
                Rect::new(area.x, y, area.width.saturating_sub(1), h),
                lines.visible,
                inline
                    .filter(|_| !app.media_hidden(message))
                    .and_then(|media| {
                        let start = media_start.max(top);
                        let end = (media_start + media_height).min(top + usize::from(area.height));
                        (end > start).then(|| {
                            (
                                media.clone(),
                                Rect::new(
                                    area.x + 2,
                                    area.y + (start - top) as u16,
                                    width.min(50),
                                    (end - start) as u16,
                                ),
                                (start - media_start) as u16,
                            )
                        })
                    }),
                (!continuation
                    && !multi_active
                    && !message.info.is_service
                    && before + divider >= top
                    && before + divider < top + usize::from(area.height))
                .then(|| area.y + (before + divider - top) as u16),
                message.retryable(),
                content,
                color,
                message.outgoing,
                multi_checked,
            ));
        }
        before += height;
    }
    for (id, rect, lines, inline, header, retryable, content, color, outgoing, checked) in visible {
        let selected = Some(id) == app.selected_message;
        for (index, line) in lines.iter().enumerate() {
            let row = Rect::new(rect.x, rect.y + index as u16, rect.width, 1);
            let body = row.y >= content.y && row.y < content.bottom();
            draw_line(
                frame,
                row,
                line,
                if body && selected {
                    palette().selection()
                } else {
                    palette().base()
                },
            );
            if body {
                let bar = if !palette().is_monochrome() {
                    "▎"
                } else if outgoing {
                    "┃"
                } else {
                    "│"
                };
                let marker = if checked {
                    "✓"
                } else if selected {
                    "▸"
                } else {
                    " "
                };
                let buf = frame.buffer_mut();
                if row.y == content.y {
                    buf[(row.x, row.y)]
                        .set_symbol(marker)
                        .set_fg(palette().accent);
                }
                buf[(row.x + 1, row.y)].set_symbol(bar).set_fg(color);
            }
        }
        if !content.is_empty() {
            app.hit_targets.push((content, Target::Message(id)));
        }
        if let Some((media, area, skip)) = inline {
            if media.path.is_none()
                && media.file_id > 0
                && !app.visible_media.contains(&media.file_id)
            {
                app.visible_media.push(media.file_id);
            }
            if media.kind == MediaKind::Animation
                && let Some(detail) = &media.detail
                && detail.path.is_none()
                && detail.file_id > 0
                && !app
                    .visible_animations
                    .iter()
                    .any(|(id, _, _)| *id == detail.file_id)
            {
                app.visible_animations.push((
                    detail.file_id,
                    detail.size,
                    detail.builtin_animation,
                ));
            }
            inline_media_view(frame, app, area, &media, media_height as u16, skip);
            app.hit_targets.push((area, Target::Media(id)));
        }
        if let Some(y) = header
            && (Some(id) == app.selected_message || retryable)
        {
            let menu = Rect::new(rect.right().saturating_sub(5), y, 5.min(rect.width), 1);
            if Some(id) == app.selected_message {
                target_button(
                    frame,
                    app,
                    menu,
                    "[⋯]",
                    Target::MessageAction(id, Action::Menu),
                );
            }
            if show_reply || retryable {
                target_button(
                    frame,
                    app,
                    Rect::new(menu.x.saturating_sub(6), y, 6, 1),
                    if retryable { "[重试]" } else { "[回复]" },
                    Target::MessageAction(
                        id,
                        if retryable {
                            Action::Retry
                        } else {
                            Action::Reply
                        },
                    ),
                );
            }
        }
    }
    app.visible_read_ids = read_ids;
    app.visible_messages = visible_ids;
    app.hit_targets.extend(text_targets);
    scrollbar(frame, app, area, Pane::Timeline, top, app.timeline_max);
    if app.quote_back.is_some() && area.height > 0 {
        let label = " 返回引用前位置 · b ";
        let avail = area.width.saturating_sub(1);
        let pill_w = (text_width(label) as u16).min(avail);
        let bar = Rect::new(
            area.x + avail.saturating_sub(pill_w),
            area.bottom() - 1,
            pill_w,
            1,
        );
        let style = Style::default()
            .fg(palette().accent)
            .bg(palette().surface)
            .add_modifier(Modifier::BOLD)
            .add_modifier(if palette().is_monochrome() {
                Modifier::REVERSED
            } else {
                Modifier::empty()
            });
        draw_line(
            frame,
            bar,
            &Line::raw(text::ellipsize(label, usize::from(pill_w))),
            style,
        );
        app.hit_targets
            .push((bar, Target::Command(Action::QuoteBack)));
    } else if (top < app.timeline_max || app.store.context_window) && area.height > 0 {
        let label = if app.pending_messages > 0 {
            format!(" ↓ {} 条新消息 · 回到底部 ", app.pending_messages)
        } else {
            " ↓ 回到底部 ".into()
        };
        let avail = area.width.saturating_sub(1);
        let pill_w = (text_width(&label) as u16).min(avail);
        let button_area = Rect::new(
            area.x + avail.saturating_sub(pill_w),
            area.bottom() - 1,
            pill_w,
            1,
        );
        let style = if app.pending_messages > 0 {
            palette().primary()
        } else {
            Style::default()
                .fg(palette().accent)
                .bg(palette().surface)
                .add_modifier(Modifier::BOLD)
                .add_modifier(if palette().is_monochrome() {
                    Modifier::REVERSED
                } else {
                    Modifier::empty()
                })
        };
        draw_line(
            frame,
            button_area,
            &Line::raw(text::ellipsize(&label, usize::from(pill_w))),
            style,
        );
        app.hit_targets
            .push((button_area, Target::Command(Action::Bottom)));
    }
}

pub(super) fn multi_select_bar(frame: &mut Frame, app: &mut App, area: Rect) {
    let title = format!("多选模式 · 已选 {} 条消息", app.multi_select.len());
    draw_line(
        frame,
        Rect { height: 1, ..area },
        &Line::raw(title),
        palette().surface_base(),
    );
    let inner = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let cols = Layout::horizontal([
        Constraint::Percentage(25),
        Constraint::Percentage(25),
        Constraint::Percentage(25),
        Constraint::Percentage(25),
    ])
    .split(Rect::new(inner.x, inner.y, inner.width, 1));
    button(frame, app, cols[0], "[转发]", Action::MultiForward);
    button(frame, app, cols[1], "[复制]", Action::MultiCopy);
    button(frame, app, cols[2], "[删除]", Action::MultiDelete);
    button(frame, app, cols[3], "[取消]", Action::MultiClear);
}
