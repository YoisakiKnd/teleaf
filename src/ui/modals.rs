use super::*;

pub(super) fn action_dialog(frame: &mut Frame, app: &mut App, area: Rect, selected: usize) {
    let title = match app.menu_scope {
        crate::menu::Scope::Chat => "会话操作",
        crate::menu::Scope::Message { .. } => "消息操作",
        crate::menu::Scope::Selection => "选中文字",
    };
    let entries: Vec<_> = crate::menu::items(app).collect();
    let selected = selected.min(entries.len().saturating_sub(1));
    app.action_menu = Some(selected);
    let height = (entries.len() as u16 + 3).max(5);
    let inner = modal(frame, app, centered(area, 40, height), title);
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
    let has_scroll = entries.len() > usize::from(rows[0].height) && rows[0].width >= 4;
    let list_area = if has_scroll {
        Rect::new(
            rows[0].x,
            rows[0].y,
            rows[0].width.saturating_sub(1),
            rows[0].height,
        )
    } else {
        rows[0]
    };
    let items: Vec<_> = entries
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let label_style = if item.action == Action::Delete {
                Style::default().fg(palette().error)
            } else {
                Style::default()
            };
            let key_style = if index == selected {
                palette().muted_on_selection()
            } else {
                palette().muted_style()
            };
            ListItem::new(Line::from(vec![
                Span::styled(item.label, label_style),
                Span::styled(
                    if item.key == '\0' {
                        String::new()
                    } else {
                        format!("  {}", item.key)
                    },
                    key_style,
                ),
            ]))
            .style(if index == selected {
                palette().selection()
            } else {
                Style::default()
            })
        })
        .collect();
    let mut state = ListState::default().with_selected((!entries.is_empty()).then_some(selected));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_symbol("› ")
            .highlight_style(Style::default()),
        list_area,
        &mut state,
    );
    for (row, item) in entries
        .iter()
        .skip(state.offset())
        .take(usize::from(list_area.height))
        .enumerate()
    {
        app.hit_targets.push((
            Rect::new(list_area.x, list_area.y + row as u16, list_area.width, 1),
            Target::Action(item.action),
        ));
    }
    if has_scroll {
        scrollbar(
            frame,
            app,
            rows[0],
            Pane::Modal,
            selected,
            entries.len().saturating_sub(1),
        );
    }
    let checking = matches!(app.menu_scope, crate::menu::Scope::Message { .. })
        && crate::menu::permissions(app).is_none();
    frame.render_widget(
        Paragraph::new(if checking {
            "正在读取消息权限…"
        } else {
            "Enter 确认 · Esc 关闭"
        })
        .style(palette().muted_style()),
        rows[1],
    );
}

pub(super) fn sticker_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    // Telegram-like tray anchored above the composer, with tabs and a thumbnail grid.
    let column = chat_column(app, area);
    let ch = composer_height(app, column.width, column.height);
    let timeline = Rect {
        height: column.height.saturating_sub(ch),
        ..column
    };
    let height = timeline.height.min(14);
    let tray = Rect::new(
        timeline.x,
        timeline.bottom() - height,
        timeline.width,
        height,
    );
    // Share the composer's separator and leave the sidebar divider intact.
    frame.render_widget(Clear, tray);
    frame.buffer_mut().set_style(tray, palette().surface_base());
    app.hit_targets.push((tray, Target::Modal));
    let inner = Rect::new(tray.x + 1, tray.y + 1, tray.width - 2, tray.height - 1);
    app.hit_targets.push((inner, Target::Panel(Pane::Modal)));
    draw_line(
        frame,
        Rect::new(inner.x, tray.y, inner.width - 3, 1),
        &Line::raw("贴纸 / GIF · 点击发送"),
        palette().surface_base().fg(palette().accent),
    );
    button(
        frame,
        app,
        Rect::new(inner.right() - 3, tray.y, 3, 1),
        "[×]",
        Action::Cancel,
    );
    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(if inner.height >= 9 { 1 } else { 0 }),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(if inner.height >= 6 { 1 } else { 0 }),
    ])
    .split(inner);
    let tabs = app.sticker_tabs();
    let selected = tabs
        .iter()
        .position(|(tab, _)| *tab == app.sticker_panel.tab)
        .unwrap_or(0);
    let available = parts[0].width.saturating_sub(6);
    let tab_width = 10u16.min(available.max(1));
    let capacity = usize::from(available / tab_width).max(1);
    let start = selected.saturating_sub(capacity - 1);
    button(
        frame,
        app,
        Rect::new(parts[0].x, parts[0].y, 3, 1),
        "‹",
        Action::StickerPrevious,
    );
    for (i, (tab, label)) in tabs.into_iter().skip(start).take(capacity).enumerate() {
        let rect = Rect::new(
            parts[0].x + 3 + i as u16 * tab_width,
            parts[0].y,
            tab_width,
            1,
        )
        .intersection(parts[0]);
        frame.render_widget(
            Paragraph::new(crate::text::ellipsize(
                &label,
                usize::from(tab_width.saturating_sub(1)),
            ))
            .style(if tab == app.sticker_panel.tab {
                palette().primary()
            } else {
                palette().muted_style()
            }),
            rect,
        );
        app.hit_targets.push((rect, Target::StickerTab(tab)));
    }
    button(
        frame,
        app,
        Rect::new(parts[0].right().saturating_sub(3), parts[0].y, 3, 1),
        "›",
        Action::StickerNext,
    );
    let title = match app.sticker_panel.tab {
        crate::stickers::Tab::Recent => "最近使用".into(),
        crate::stickers::Tab::Favorites => "收藏的贴纸".into(),
        crate::stickers::Tab::Gifs => "已保存的 GIF".into(),
        crate::stickers::Tab::Set(id) => app
            .store
            .installed_sticker_sets
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, name)| name.clone())
            .unwrap_or("贴纸包".into()),
        crate::stickers::Tab::Search => format!("搜索：{}", app.sticker_panel.submitted),
    };
    let grid = parts[2];
    let columns = usize::from((grid.width / 12).max(1)).min(6);
    let tile_height = if grid.height >= 8 {
        (grid.height / 2).clamp(3, 5)
    } else {
        grid.height.clamp(1, 5)
    };
    app.sticker_panel.preview_visible = tile_height >= 3;
    let rows = usize::from((grid.height / tile_height).max(1));
    app.sticker_panel.columns = columns;
    app.sticker_panel.rows = rows;
    let total = app.sticker_items().len();
    app.sticker_cursor = app.sticker_cursor.min(total.saturating_sub(1));
    let selected_row = app.sticker_cursor / columns;
    if selected_row < app.sticker_panel.top {
        app.sticker_panel.top = selected_row;
    }
    if selected_row >= app.sticker_panel.top + rows {
        app.sticker_panel.top = selected_row + 1 - rows;
    }
    let total_rows = total.div_ceil(columns).max(1);
    app.sticker_panel.top = app.sticker_panel.top.min(total_rows.saturating_sub(rows));
    if parts[1].height > 0 {
        let progress = if total_rows > rows {
            format!(" · 第 {}/{} 行", selected_row + 1, total_rows)
        } else {
            String::new()
        };
        frame.render_widget(
            Paragraph::new(crate::text::ellipsize(
                &format!("{title}{progress}"),
                usize::from(parts[1].width),
            ))
            .style(palette().muted_style()),
            parts[1],
        );
    }
    if total == 0 {
        let loading = app.sticker_panel.loading
            || matches!(app.sticker_panel.tab,crate::stickers::Tab::Set(id) if app.sticker_panel.requested_sets.contains(&id));
        let (empty_title, empty_hint) = if app.sticker_panel.tab == crate::stickers::Tab::Gifs {
            (
                "这里还没有已保存的 GIF",
                "在 Telegram 保存的 GIF 会显示在这里",
            )
        } else if loading {
            ("正在加载贴纸…", "可切换贴纸包，或在下面搜索")
        } else {
            ("这里还没有贴纸", "可切换贴纸包，或在下面搜索")
        };
        empty(frame, grid, empty_title, empty_hint);
    }
    let start = app.sticker_panel.top * columns;
    let stickers: Vec<_> = app
        .sticker_items()
        .iter()
        .skip(start)
        .take(columns * rows)
        .cloned()
        .collect();
    let mut animated_selected = false;
    for (i, sticker) in stickers.into_iter().enumerate() {
        let index = start + i;
        let tile = Rect::new(
            grid.x + (i % columns) as u16 * (grid.width / columns as u16),
            grid.y + (i / columns) as u16 * tile_height,
            grid.width / columns as u16,
            tile_height,
        )
        .intersection(grid);
        let tile_selected = index == app.sticker_cursor && !app.sticker_panel.search_focus;
        if tile.height < 3 {
            frame.render_widget(
                Paragraph::new(sticker.emoji)
                    .style(if tile_selected {
                        palette().selection().add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    })
                    .alignment(Alignment::Center),
                tile,
            );
            app.hit_targets.push((tile, Target::Sticker(index)));
            continue;
        }
        if tile_selected {
            frame.buffer_mut().set_style(tile, palette().selection());
            frame.render_widget(
                Paragraph::new("▸").style(Style::default().fg(palette().accent)),
                Rect::new(tile.x, tile.y, 1, 1),
            );
        }
        let image_area = Rect::new(tile.x + 1, tile.y, tile.width - 2, tile.height);
        let tile_size = Size::new(image_area.width, image_area.height);
        let mut rendered = false;
        if tile_selected
            && sticker.preview.kind == MediaKind::Animation
            && app.window_focused
            && let (detail_id, Some(detail_path)) = sticker.preview.detail_file()
            && detail_id > 0
        {
            animated_selected = true;
            if let Some(image) = app.media.animation_view(detail_id, detail_path, tile_size) {
                let image_area = centered(image_area, image.size().width, image.size().height);
                frame.render_widget(Image::new(image).allow_clipping(true), image_area);
                finish_sixel(frame, image_area, &app.media.protocol_name);
                rendered = true;
            }
        }
        if !rendered {
            if let Some(path) = &sticker.preview.path {
                app.media.request(sticker.preview.file_id, path, tile_size);
                if let Some(image) = app.media.get(sticker.preview.file_id, tile_size) {
                    let image_area = centered(image_area, image.size().width, image.size().height);
                    frame.render_widget(Image::new(image).allow_clipping(true), image_area);
                    finish_sixel(frame, image_area, &app.media.protocol_name);
                } else {
                    frame.render_widget(
                        Paragraph::new(sticker.emoji).alignment(Alignment::Center),
                        image_area,
                    );
                }
            } else {
                frame.render_widget(
                    Paragraph::new(sticker.emoji).alignment(Alignment::Center),
                    image_area,
                );
            }
        }
        app.hit_targets.push((tile, Target::Sticker(index)));
    }
    if !animated_selected {
        app.media.stop_animation();
    }
    let search = Layout::horizontal([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(8),
    ])
    .split(parts[3]);
    let search_focused = app.sticker_panel.search_focus;
    if search_focused {
        frame.buffer_mut().set_style(
            Rect::new(parts[3].x, parts[3].y, search[0].width + search[1].width, 1),
            palette().base(),
        );
    }
    frame.render_widget(
        Paragraph::new("/ ").style(
            Style::default()
                .fg(if search_focused {
                    palette().accent
                } else {
                    palette().muted
                })
                .add_modifier(if search_focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        ),
        search[0],
    );
    app.hit_targets.push((
        search[0],
        Target::Cursor(Editor::StickerSearch, app.sticker_panel.query_cursor),
    ));
    let value = app.sticker_panel.query.clone();
    editor(
        frame,
        app,
        search[1],
        Editor::StickerSearch,
        &value,
        app.sticker_panel.query_cursor,
        false,
    );
    if value.is_empty() {
        frame.render_widget(
            Paragraph::new("搜索贴纸 / 表情…").style(palette().muted_style()),
            search[1],
        );
    }
    button(frame, app, search[2], "[搜索]", Action::StickerSearch);
    let footer = Layout::horizontal([Constraint::Min(1), Constraint::Length(12)]).split(parts[4]);
    let summary = if total_rows > rows && parts[1].height == 0 {
        format!("{total} 张 · {}/{}行", selected_row + 1, total_rows)
    } else {
        format!("{total} 张 · Enter 发送 · Tab 搜索")
    };
    frame.render_widget(
        Paragraph::new(crate::text::ellipsize(
            &summary,
            usize::from(footer[0].width),
        ))
        .style(palette().muted_style()),
        footer[0],
    );
    let is_gif_tab = app.sticker_panel.tab == crate::stickers::Tab::Gifs;
    let favorite = !is_gif_tab
        && app
            .sticker_items()
            .get(app.sticker_cursor)
            .is_some_and(|s| {
                app.store
                    .favorite_stickers
                    .iter()
                    .any(|f| f.file_id == s.file_id)
            });
    button(
        frame,
        app,
        footer[1],
        if is_gif_tab {
            "[×移除GIF]"
        } else if favorite {
            "[★取消收藏]"
        } else {
            "[☆收藏]"
        },
        Action::StickerFavorite,
    );
}

pub(super) fn attachment_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let picker = app.attachments.as_ref().unwrap();
    let photos = picker.photos;
    let mode = if photos {
        "发送图片"
    } else {
        "发送原文件"
    };
    let title = if picker.reply_to.is_some() {
        format!("{mode} · 回复{}", if photos { " · 媒体" } else { "" })
    } else {
        format!("{mode}{}", if photos { " · 媒体" } else { "" })
    };
    let inner = modal(frame, app, centered(area, 86, 25), &title);
    let compact_tools = inner.width < 42;
    let wide = inner.width >= 48;
    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(2),
        Constraint::Length(if inner.height >= 10 { 2 } else { 1 }),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let tools = Layout::horizontal([
        Constraint::Length(if compact_tools { 8 } else { 14 }),
        Constraint::Length(if compact_tools { 8 } else { 12 }),
        Constraint::Length(if compact_tools { 6 } else { 10 }),
        Constraint::Length(if compact_tools { 6 } else { 9 }),
        Constraint::Min(0),
    ])
    .split(parts[0]);
    let picker = app.attachments.as_mut().unwrap();
    let focus = picker.focus;
    let directory = crate::text::ellipsize(
        &picker.directory.to_string_lossy(),
        usize::from(parts[1].width),
    );
    let preparing = picker.preparing.is_some();
    let quick = picker.quick_confirm;
    let count = picker.selected.len();
    let path = picker.path.clone();
    let path_cursor = picker.path_cursor;
    let caption = picker.caption.clone();
    let caption_cursor = picker.caption_cursor;
    let error = picker.error.clone();
    let browser_rows = if wide {
        parts[3].height
    } else {
        parts[3].height.saturating_sub(1).max(1)
    };
    picker.visible = usize::from(browser_rows).max(1);
    picker.offset = picker
        .offset
        .min(picker.entries.len().saturating_sub(picker.visible));
    let segments = match (photos, compact_tools) {
        (true, false) => ["[● 压缩图片]", "[○ 原文件]"],
        (false, false) => ["[○ 压缩图片]", "[● 原文件]"],
        (true, true) => ["[● 图]", "[○ 件]"],
        (false, true) => ["[○ 图]", "[● 件]"],
    };
    button(frame, app, tools[0], segments[0], Action::AttachmentPhotos);
    button(frame, app, tools[1], segments[1], Action::AttachmentFiles);
    button(
        frame,
        app,
        tools[2],
        if compact_tools {
            "[粘贴]"
        } else {
            "[粘贴 F7]"
        },
        Action::PasteClipboard,
    );
    button(
        frame,
        app,
        tools[3],
        if compact_tools {
            "[上级]"
        } else {
            "[上一级]"
        },
        Action::AttachmentParent,
    );
    let hint = if photos {
        "媒体 · 图片转 JPEG"
    } else {
        "保持原画质与原格式"
    };
    draw_line(frame, tools[4], &muted(hint), palette().base());
    if photos {
        let fields =
            Layout::horizontal([Constraint::Min(1), Constraint::Length(16)]).split(parts[1]);
        draw_line(frame, fields[0], &muted(directory), palette().base());
        button(
            frame,
            app,
            fields[1],
            if app.attachments.as_ref().unwrap().spoiler {
                "[●] 剧透模糊 F10"
            } else {
                "[ ] 剧透模糊 F10"
            },
            Action::AttachmentSpoiler,
        );
    } else {
        draw_line(frame, parts[1], &muted(directory), palette().base());
    }
    let path_focused = focus == crate::attachments::Focus::Path;
    if path_focused {
        frame.buffer_mut().set_style(parts[2], palette().base());
    }
    let path_cols = Layout::horizontal([Constraint::Length(6), Constraint::Min(1)]).split(parts[2]);
    frame.render_widget(
        Paragraph::new("路径: ").style(
            Style::default()
                .fg(if path_focused {
                    palette().accent
                } else {
                    palette().muted
                })
                .add_modifier(if path_focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        ),
        path_cols[0],
    );
    app.hit_targets.push((
        path_cols[0],
        Target::Cursor(Editor::AttachmentPath, path_cursor),
    ));
    editor(
        frame,
        app,
        path_cols[1],
        Editor::AttachmentPath,
        &path,
        path_cursor,
        false,
    );
    if path.is_empty() {
        frame.render_widget(
            Paragraph::new(crate::text::ellipsize(
                "粘贴/拖入路径，或点击下方文件（Tab 切换）",
                usize::from(path_cols[1].width),
            ))
            .style(palette().muted_style()),
            path_cols[1],
        );
    }

    let (browser_area, queue_area) = if wide {
        let cols = Layout::horizontal([
            Constraint::Percentage(60),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .split(parts[3]);
        (cols[0], Some((cols[1], cols[2])))
    } else {
        let stack = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(parts[3]);
        (stack[0], Some((Rect::default(), stack[1])))
    };

    let browser_focused = focus == crate::attachments::Focus::Browser;
    let picker = app.attachments.as_ref().unwrap();
    let total_entries = picker.entries.len();
    let offset = picker.offset;
    let visible = picker.visible;
    let has_browser_scroll = total_entries > visible && browser_area.width >= 4;
    if let Some((divider, _)) = queue_area
        && wide
        && !has_browser_scroll
    {
        for row in 0..divider.height {
            frame.render_widget(
                Paragraph::new("│").style(Style::default().fg(palette().border)),
                Rect::new(divider.x, divider.y + row, 1, 1),
            );
        }
    }
    let entry_width = if has_browser_scroll {
        browser_area.width.saturating_sub(1)
    } else {
        browser_area.width
    };
    let entries: Vec<_> = picker
        .entries
        .iter()
        .enumerate()
        .skip(offset)
        .take(visible)
        .map(|(i, e)| {
            let parent = i == 0
                && e.directory
                && e.path == picker.directory.parent().unwrap_or(&picker.directory);
            let name = if parent {
                "..".into()
            } else {
                e.path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            let mark = if e.directory {
                "/"
            } else if picker.selected.contains(&e.identity) {
                "✓"
            } else {
                " "
            };
            (
                i,
                format!("{mark} {name}"),
                i == picker.cursor,
                e.bytes.map(crate::attachments::display_size),
                !e.directory && crate::attachments::photo_paths(std::slice::from_ref(&e.path)),
            )
        })
        .collect();
    for (row, (index, label, selected, bytes, photo)) in entries.into_iter().enumerate() {
        let rect = Rect::new(browser_area.x, browser_area.y + row as u16, entry_width, 1);
        let style = if selected && browser_focused {
            palette()
                .selection()
                .fg(palette().accent)
                .add_modifier(Modifier::BOLD)
        } else if selected {
            Style::default()
                .fg(palette().muted)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        attachment_file_line(frame, rect, &label, bytes.as_deref(), photo, style);
        app.hit_targets.push((rect, Target::AttachmentEntry(index)));
    }
    if has_browser_scroll {
        scrollbar(
            frame,
            app,
            browser_area,
            Pane::Modal,
            offset,
            total_entries.saturating_sub(visible),
        );
    }

    if let Some((_, queue_col)) = queue_area {
        let picker = app.attachments.as_mut().unwrap();
        picker.queue_visible = picker
            .selected
            .len()
            .min(6)
            .min(usize::from(queue_col.height.saturating_sub(1)))
            .max(1);
        picker.queue_offset = picker
            .queue_offset
            .min(picker.selected.len().saturating_sub(picker.queue_visible));
        let queue_offset = picker.queue_offset;
        let queue_visible = picker.queue_visible;
        let preview_path = wide
            .then(|| {
                picker
                    .selected
                    .get(queue_offset)
                    .filter(|p| crate::attachments::photo_paths(std::slice::from_ref(*p)))
                    .cloned()
            })
            .flatten();
        let preview_id = preview_path
            .as_ref()
            .and_then(|p| picker.file_info.get(p))
            .map(|f| f.preview_id);
        let photo_detail = preview_path
            .as_ref()
            .filter(|_| photos)
            .and_then(|path| picker.file_info.get(path)?.photo_summary.clone());
        let selected: Vec<_> = picker
            .selected
            .iter()
            .enumerate()
            .map(|(i, p)| {
                (
                    i,
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    picker
                        .file_info
                        .get(p)
                        .map(|meta| format_bytes(meta.file_size)),
                )
            })
            .collect();
        if wide {
            frame.render_widget(
                Paragraph::new(format!("已选 {}/10 · 滚动/移除", selected.len()))
                    .style(Style::default().fg(palette().accent)),
                Rect::new(queue_col.x, queue_col.y, queue_col.width, 1),
            );
            app.hit_targets.push((queue_col, Target::AttachmentQueue));
            let queue_rows = selected.len().min(queue_visible);
            let queue_max = selected.len().saturating_sub(queue_visible);
            let list = Rect::new(
                queue_col.x,
                queue_col.y + 1,
                queue_col.width,
                queue_rows as u16,
            );
            for (row, (index, name, bytes)) in selected
                .into_iter()
                .skip(queue_offset)
                .take(queue_rows)
                .enumerate()
            {
                let rect = Rect::new(
                    queue_col.x,
                    queue_col.y + 1 + row as u16,
                    queue_col.width - u16::from(queue_max > 0),
                    1,
                );
                attachment_file_line(
                    frame,
                    rect,
                    &format!("× {name}"),
                    bytes.as_deref(),
                    false,
                    palette().base(),
                );
                app.hit_targets
                    .push((rect, Target::AttachmentRemove(index)));
            }
            scrollbar(
                frame,
                app,
                list,
                Pane::AttachmentQueue,
                queue_offset,
                queue_max,
            );
            if let Some(path) = preview_path {
                let info_row = queue_col.y + 1 + queue_rows as u16;
                let has_info = photo_detail.is_some() && info_row < queue_col.bottom();
                if let Some(summary) = photo_detail.filter(|_| has_info) {
                    draw_line(
                        frame,
                        Rect::new(queue_col.x, info_row, queue_col.width, 1),
                        &muted(summary),
                        palette().base(),
                    );
                }
                let preview = Rect::new(
                    queue_col.x,
                    info_row + u16::from(has_info),
                    queue_col.width,
                    queue_col
                        .height
                        .saturating_sub(1 + queue_rows as u16 + u16::from(has_info)),
                );
                let size = Size::new(preview.width, preview.height);
                let id = preview_id.unwrap_or_else(|| crate::attachments::preview_id(&path));
                app.media.request(id, &path.to_string_lossy(), size);
                if let Some(image) = app.media.get(id, size) {
                    let image_area = centered(preview, image.size().width, image.size().height);
                    frame.render_widget(Image::new(image).allow_clipping(true), image_area);
                    finish_sixel(frame, image_area, &app.media.protocol_name);
                }
            }
        } else {
            let summary = if let Some((_, first, _)) = selected.get(queue_offset) {
                if selected.len() > 1 {
                    format!("已选 {}/10 · × {first} 等", selected.len())
                } else {
                    format!("已选 1/10 · × {first}")
                }
            } else {
                "已选 0/10 · 点击文件选择".into()
            };
            draw_line(
                frame,
                queue_col,
                &muted(crate::text::ellipsize(
                    &summary,
                    usize::from(queue_col.width),
                )),
                palette().base(),
            );
            if !selected.is_empty() {
                app.hit_targets
                    .push((queue_col, Target::AttachmentRemove(queue_offset)));
            } else {
                app.hit_targets.push((queue_col, Target::AttachmentQueue));
            }
        }
    }

    let caption_focused = focus == crate::attachments::Focus::Caption;
    if caption_focused {
        frame.buffer_mut().set_style(parts[4], palette().base());
    }
    let caption_cols =
        Layout::horizontal([Constraint::Length(6), Constraint::Min(1)]).split(parts[4]);
    frame.render_widget(
        Paragraph::new("说明: ").style(
            Style::default()
                .fg(if caption_focused {
                    palette().accent
                } else {
                    palette().muted
                })
                .add_modifier(if caption_focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        ),
        caption_cols[0],
    );
    app.hit_targets.push((
        caption_cols[0],
        Target::Cursor(Editor::AttachmentCaption, caption_cursor),
    ));
    app.attachments.as_mut().unwrap().caption_width =
        usize::from(caption_cols[1].width.saturating_sub(1)).max(1);
    editor(
        frame,
        app,
        caption_cols[1],
        Editor::AttachmentCaption,
        &caption,
        caption_cursor,
        false,
    );
    if caption.is_empty() {
        frame.render_widget(
            Paragraph::new(crate::text::ellipsize(
                "添加说明（可选，Tab 或点击输入）",
                usize::from(caption_cols[1].width),
            ))
            .style(palette().muted_style()),
            caption_cols[1],
        );
    }
    frame.render_widget(
        Paragraph::new(crate::text::ellipsize(
            if preparing {
                "正在压缩图片…"
            } else {
                error.as_deref().unwrap_or(if quick {
                    "Enter / F8 发送 · F5 切换模式"
                } else {
                    "Enter 选择 · Space 多选 · F5 切换模式 · F8 发送"
                })
            },
            usize::from(parts[5].width),
        ))
        .style(Style::default().fg(
            if app.attachments.as_ref().unwrap().error.is_some() {
                palette().error
            } else {
                palette().muted
            },
        )),
        parts[5],
    );
    let footer = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(parts[6]);
    button(
        frame,
        app,
        footer[0],
        &format!("[{mode} ({count})]"),
        Action::Confirm,
    );
    button(frame, app, footer[1], "[取消]", Action::Cancel);
}

pub(super) fn attachment_file_line(
    frame: &mut Frame,
    rect: Rect,
    name: &str,
    bytes: Option<&str>,
    photo: bool,
    style: Style,
) {
    let mut name_rect = rect;
    if let Some(bytes) = bytes {
        let width = text_width(bytes) as u16;
        if rect.width > width + 5 {
            name_rect.width -= width + 1;
            draw_line(
                frame,
                Rect::new(rect.right() - width, rect.y, width, 1),
                &muted(bytes),
                style,
            );
        }
    }
    let marker = if photo && name_rect.width >= 12 {
        " ▧"
    } else {
        ""
    };
    let name = crate::text::ellipsize(
        name,
        usize::from(name_rect.width).saturating_sub(text_width(marker)),
    );
    let line = Line::from(vec![
        Span::raw(name),
        Span::styled(marker, palette().muted_style()),
    ]);
    draw_line(frame, name_rect, &line, style);
}

pub(super) fn quick_switcher_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let global = app.global_message_mode();
    let title = if global {
        "全局消息搜索 · Tab 切换"
    } else {
        "快速切换会话 · Ctrl+K"
    };
    let inner = modal(frame, app, centered(area, 58, 20), title);
    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let query = app
        .quick_switcher
        .as_ref()
        .map(|sw| sw.query.clone())
        .unwrap_or_default();
    let cursor = app.quick_switcher.as_ref().map_or(0, |sw| sw.cursor);
    frame.buffer_mut().set_style(parts[0], palette().base());
    let search_cols =
        Layout::horizontal([Constraint::Length(3), Constraint::Min(1)]).split(parts[0]);
    frame.render_widget(
        Paragraph::new(" ⌕ ").style(
            Style::default()
                .fg(palette().accent)
                .add_modifier(Modifier::BOLD),
        ),
        search_cols[0],
    );
    app.hit_targets
        .push((search_cols[0], Target::Cursor(Editor::QuickSwitch, cursor)));
    editor(
        frame,
        app,
        search_cols[1],
        Editor::QuickSwitch,
        &query,
        cursor,
        false,
    );
    if query.is_empty() {
        frame.render_widget(
            Paragraph::new(crate::text::ellipsize(
                if global {
                    "输入关键词搜索所有会话…"
                } else {
                    "输入会话名、@用户名或最近消息…"
                },
                usize::from(search_cols[1].width),
            ))
            .style(palette().muted_style()),
            search_cols[1],
        );
    }
    frame.render_widget(
        Paragraph::new("─".repeat(usize::from(parts[1].width)))
            .style(Style::default().fg(palette().border)),
        parts[1],
    );
    let entries = app.quick_entries();
    let list_area = parts[2];
    let visible = usize::from(list_area.height / 2).max(1);
    app.modal_visible = visible;
    let selected = {
        let sw = app.quick_switcher.as_mut().unwrap();
        sw.selected = sw.selected.min(entries.len().saturating_sub(1));
        sw.scroll = sw.scroll.min(entries.len().saturating_sub(visible));
        if sw.selected < sw.scroll {
            sw.scroll = sw.selected;
        } else if sw.selected >= sw.scroll + visible {
            sw.scroll = sw.selected + 1 - visible;
        }
        sw.selected
    };
    let scroll = app.quick_switcher.as_ref().unwrap().scroll;
    if entries.is_empty() {
        empty(
            frame,
            list_area,
            if global {
                "没有匹配的消息"
            } else {
                "没有匹配的会话"
            },
            "尝试其他关键词，或按 Esc 关闭",
        );
    } else {
        let has_scroll = entries.len() > visible && list_area.width >= 6;
        let row_w = if has_scroll {
            list_area.width.saturating_sub(1)
        } else {
            list_area.width
        };
        for (i, (id, title, sub, remote)) in entries.iter().skip(scroll).take(visible).enumerate() {
            let abs = scroll + i;
            let is_sel = abs == selected;
            let y = list_area.y + (i * 2) as u16;
            let h = 2u16.min(list_area.bottom().saturating_sub(y));
            if h == 0 {
                break;
            }
            let rect = Rect::new(list_area.x, y, row_w, h);
            let chat = (!global).then(|| app.store.chat(*id)).flatten();
            let badge = if *remote {
                " 全局 ".to_owned()
            } else if let Some(c) = chat
                && c.unread > 0
            {
                if c.unread > 999 {
                    " 999+ ".to_owned()
                } else {
                    format!(" {} ", c.unread)
                }
            } else {
                String::new()
            };
            let badge_w = text_width(badge.as_str());
            let prefix = if is_sel { "› " } else { "  " };
            let text_w = usize::from(row_w).saturating_sub(2);
            let title_str = crate::text::ellipsize(
                title,
                text_w.saturating_sub(badge_w + usize::from(badge_w > 0)),
            );
            let pad = text_w.saturating_sub(text_width(title_str.as_str()) + badge_w);
            let badge_style = if *remote || chat.is_some_and(|c| c.muted) {
                palette().muted_style().bg(palette().surface)
            } else {
                palette().primary()
            };
            let mut row_lines = vec![Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default().fg(if is_sel {
                        palette().accent
                    } else {
                        palette().muted
                    }),
                ),
                Span::styled(title_str, Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(" ".repeat(pad)),
                Span::styled(badge, badge_style),
            ])];
            if h >= 2 {
                let sub_style = if is_sel {
                    palette().muted_on_selection()
                } else {
                    palette().muted_style()
                };
                row_lines.push(Line::styled(
                    format!("  {}", excerpt(sub, text_w)),
                    sub_style,
                ));
            }
            frame.render_widget(
                Paragraph::new(row_lines).style(if is_sel {
                    palette().selection()
                } else {
                    palette().surface_base()
                }),
                rect,
            );
            if global {
                if let Some((chat, message)) = app.global_hit_key(*id as usize) {
                    app.hit_targets
                        .push((rect, Target::GlobalSearchHit(chat, message)));
                }
            } else {
                app.hit_targets.push((rect, Target::QuickSwitchChat(*id)));
            }
        }
        if has_scroll {
            scrollbar(
                frame,
                app,
                list_area,
                Pane::Modal,
                scroll,
                entries.len().saturating_sub(visible),
            );
        }
    }
    if app.global_has_more() {
        button(
            frame,
            app,
            parts[3],
            "[加载更多 ↓] · Enter 打开",
            Action::MoreGlobal,
        );
        return;
    }
    frame.render_widget(
        Paragraph::new(crate::text::ellipsize(
            &format!(
                "{} 个匹配 · Tab 切换会话 / 全局消息 · Enter 打开",
                entries.len()
            ),
            usize::from(parts[3].width),
        ))
        .style(palette().muted_style()),
        parts[3],
    );
}

pub(super) fn chat_info_body(frame: &mut Frame, app: &mut App, area: Rect) {
    let Some(chat_id) = app.store.active_chat else {
        empty(frame, area, "未选择会话", "先打开一个会话查看详情");
        return;
    };
    let Some(chat) = app.store.chat(chat_id).cloned() else {
        empty(frame, area, "暂无会话详情", "等待同步会话信息…");
        return;
    };
    let rows = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(5),
    ])
    .split(area);
    let mut lines = vec![Line::styled(
        chat.title.clone(),
        Style::default()
            .fg(palette().accent)
            .add_modifier(Modifier::BOLD),
    )];
    let status = app.store.chat_status(&chat);
    let now = crate::store::unix_now();
    let subtitle = app.store.chat_status_label(&chat, now);
    if !subtitle.is_empty() {
        lines.push(Line::styled(
            subtitle,
            Style::default().fg(if status.is_online(now) {
                palette().accent
            } else {
                palette().muted
            }),
        ));
    }
    if !chat.username.is_empty() {
        lines.push(Line::styled(
            format!("@{}", chat.username.trim_start_matches('@')),
            Style::default().fg(palette().incoming),
        ));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "简介 / 信息",
        Style::default().fg(palette().accent),
    ));
    if chat.bio.is_empty() {
        lines.push(muted("暂无简介"));
    } else {
        lines.push(Line::from(chat.bio.clone()));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled("状态", Style::default().fg(palette().accent)));
    lines.push(Line::from(format!("会话 ID   {}", chat.id)));
    lines.push(Line::from(format!(
        "通知      {}",
        if chat.muted { "已静音" } else { "已开启" }
    )));
    lines.push(Line::from(format!(
        "置顶      {}",
        if chat.pinned {
            "已置顶"
        } else {
            "未置顶"
        }
    )));
    lines.push(Line::from(format!("未读消息  {}", chat.unread)));
    if let Some(pin) = &chat.pinned_message {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "置顶消息",
            Style::default().fg(palette().accent),
        ));
        lines.push(muted(excerpt(&pin.excerpt, 120)));
    }
    let pane = if app.chat_info_modal {
        Pane::Modal
    } else {
        Pane::ChatInfo
    };
    app.hit_targets.push((area, Target::Panel(pane)));
    scrolling_text(frame, app, lines, rows[0], pane);
    frame.render_widget(
        Paragraph::new("─".repeat(usize::from(rows[1].width)))
            .style(Style::default().fg(palette().border)),
        rows[1],
    );
    let row0 = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(Rect::new(rows[2].x, rows[2].y, rows[2].width, 1));
    button(
        frame,
        app,
        row0[0],
        if chat.muted {
            "[取消静音]"
        } else {
            "[静音通知]"
        },
        Action::ToggleMute,
    );
    button(
        frame,
        app,
        row0[1],
        if chat.pinned {
            "[取消置顶]"
        } else {
            "[置顶会话]"
        },
        Action::TogglePin,
    );
    let row1 = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(Rect::new(rows[2].x, rows[2].y + 1, rows[2].width, 1));
    button(frame, app, row1[0], "[搜索消息]", Action::Search);
    button(frame, app, row1[1], "[发送附件]", Action::File);
    let cell = |row: u16, col: u16| {
        Rect::new(
            rows[2].x + col * rows[2].width.div_ceil(2),
            rows[2].y + row,
            rows[2].width / 2,
            1,
        )
    };
    button(
        frame,
        app,
        cell(2, 0),
        if app.store.archived(chat_id) {
            "[取消归档]"
        } else {
            "[归档]"
        },
        Action::Archive,
    );
    button(
        frame,
        app,
        cell(2, 1),
        if chat.is_marked_as_unread || chat.unread > 0 {
            "[标为已读]"
        } else {
            "[标为未读]"
        },
        Action::MarkUnread,
    );
    button(frame, app, cell(3, 0), "[定时静音]", Action::MuteDuration);
    match chat.peer {
        Some(crate::store::ChatPeer::Private(_)) => button(
            frame,
            app,
            cell(3, 1),
            if chat.blocked {
                "[取消屏蔽]"
            } else {
                "[屏蔽用户]"
            },
            Action::Block,
        ),
        Some(_) => {
            button(frame, app, cell(3, 1), "[加入]", Action::Join);
            button(
                frame,
                app,
                cell(4, 0),
                if chat.is_channel {
                    "[取消订阅]"
                } else {
                    "[退出群组]"
                },
                Action::Leave,
            );
        }
        None => {}
    }
}

pub(super) fn help_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let inner = modal(frame, app, centered(area, 64, 24), "使用帮助");
    let lines = vec![
        Line::styled("浏览会话", Style::default().fg(palette().accent)),
        muted("单击选择 · 右键操作 · 滚轮滚动所在面板"),
        Line::from("Ctrl+K / K 快速切换会话    I 会话详情    Tab 切换面板"),
        Line::from("快速切换器：Tab 切换会话 / 全局消息搜索"),
        Line::from("↑ ↓ / j k 选择    Enter 打开    [ ] 切换分组"),
        Line::from("g 加载更早消息    m 更多会话    PgUp/PgDn 滚动消息"),
        Line::from(""),
        Line::styled("聊天与附件", Style::default().fg(palette().accent)),
        Line::from("i 写消息    Enter 消息操作/媒体预览    Space 更多操作"),
        Line::from("剧透：点击文字或按 Space 显示/隐藏    回应：PgUp/PgDn 翻页"),
        Line::from("r 回复    e 编辑    f 转发    x 回应（1-8 快捷）    d 删除"),
        Line::from("V 多选    L 链接与 @提及    B Bot 按钮    S 收藏    D 复读"),
        Line::from("p 图片 / a 文件 / Ctrl+O 附件 · t 贴纸 · / 搜索（Ctrl+F 筛选）"),
        Line::from("F7 / Ctrl+V 读取剪贴板图片、文件或文字；F8 确认发送"),
        Line::from("附件：点击多选 / 拖入路径 · Tab 说明 · F8 / Ctrl+Enter 发送"),
        Line::from("贴纸：缩略图网格 · [ ] 切换包 · / 搜索 · 点击发送"),
        Line::from("相册：h/l 或 ←→ 切图    预览内 [ ] 切换    T 话题"),
        Line::from("v / Enter 预览或下载    o 用系统程序打开    E 另存为"),
        Line::from("F9 代理设置（登录页可用，支持 SOCKS5 / HTTP / MTProto / 环境变量）"),
        Line::from(""),
        Line::styled("输入与导航", Style::default().fg(palette().accent)),
        Line::from("↑ ↓ 多行移光标    Alt/Shift+Enter 或 Ctrl+J 换行"),
        Line::from("Tab 保留草稿并浏览消息    Esc 离开输入或取消回复/编辑"),
        Line::from("Alt+S 静音发送 · 附件 F10 剧透 · 转发 F5 隐藏发送者 / F8 去掉说明"),
        Line::from("搜索：Ctrl+F 切换类型 · g 加载更多 · /date YYYY-MM-DD 跳转"),
        Line::from("F8 机器人键盘 · @ / : 补全 · ↑↓ 选择 · Tab/Enter 插入"),
        Line::from("Markdown：**粗体**  *斜体*  ~~删除线~~  ||剧透||"),
        Line::from("行内代码 `code`    代码块 ```    [链接](https://…)"),
        Line::from("Ctrl+W / Alt+BS 删词    Ctrl+C 复制选中文字"),
        Line::from("F 分组    M 静音    P 置顶    C 评论串    J 跳转引用"),
        Line::from("多选：a 全选可见消息    c 复制    f 转发    d 删除"),
        Line::from("Alt+←/→ 按词跳转    Ctrl+U 清空    Ctrl+A 全选"),
        Line::from("Enter 提交    Esc 取消当前操作    s 设置（t 切换配色）"),
        Line::from("c 复制消息 · F6 鼠标开关 · F2 官网 / F3 修改 API（登录或设置）"),
        Line::from("q 关闭弹窗或在主界面退出 · Ctrl+Q 随时退出"),
        Line::from("拖选文字 · 双击选词 / 打开媒体 · 拖动滚动条"),
        Line::from("图片：滚轮或 +/- 缩放 · 拖动或方向键平移 · 0 复位"),
        muted("终端自带的选字修饰键因终端而异，可用 F6 暂停鼠标。"),
        Line::from(""),
        Line::styled("API 凭据与官网注册", Style::default().fg(palette().accent)),
        Line::from("已有应用：登录 my.telegram.org/apps 复制原 API ID / Hash。"),
        Line::from("每个号码只能创建一个 API ID，已有应用无需重新注册。"),
        Line::from("官网 ERROR 是 Telegram 的注册错误，客户端无法代为修复。"),
        Line::from("联系发布者提供含 Teleaf 项目凭据的安装包，可免手动注册。"),
        muted("二维码登录也需要应用凭据；官方示例 ID 不适合发行。"),
    ];
    scrolling_text(frame, app, lines, inner, Pane::Modal);
}

pub(super) fn settings_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let inner = modal(frame, app, centered(area, 70, 23), "设置与连接");
    let ready = app.auth.state == "authorizationStateReady";
    let rows = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(u16::from(ready)),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(u16::from(ready)),
    ])
    .split(inner);
    draw_line(
        frame,
        rows[1],
        &muted("─".repeat(usize::from(inner.width))),
        palette().surface_base(),
    );
    let halves = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]);
    let controls = halves.split(rows[3]);
    if ready {
        let split = Layout::horizontal([Constraint::Min(1), Constraint::Length(8)]).split(rows[7]);
        let label = format!(
            "下载目录 {}",
            app.download_dir.as_deref().unwrap_or("系统默认")
        );
        draw_line(frame, split[0], &muted(label), palette().surface_base());
        if app.download_dir.is_some() {
            button(frame, app, split[1], "[重置]", Action::ResetDownloads);
        }
    }
    if ready {
        let size = app.parity.storage_size.map_or("—".into(), format_bytes);
        let summary = if app.parity.storage_confirmation {
            "清理本机缓存？".into()
        } else {
            format!("TDLib 缓存 {size}")
        };
        let split = Layout::horizontal([Constraint::Min(1), Constraint::Length(10)]).split(rows[2]);
        draw_line(frame, split[0], &muted(summary), palette().surface_base());
        if !app.parity.storage_confirmation {
            button(frame, app, split[1], "[退出登录]", Action::Logout);
        }
    }
    if app.parity.storage_confirmation {
        button(
            frame,
            app,
            controls[0],
            "[确认清理]",
            Action::ConfirmStorage,
        );
        button(frame, app, controls[1], "[取消]", Action::CancelStorage);
    } else {
        button(
            frame,
            app,
            if ready { controls[0] } else { rows[3] },
            "[代理设置 · p]",
            Action::ProxySettings,
        );
        if ready {
            button(
                frame,
                app,
                controls[1],
                "[清理缓存 · c]",
                Action::CleanStorage,
            );
        }
    }
    button(
        frame,
        app,
        rows[4],
        &format!("[配色：{} · t]", palette().name),
        Action::CycleTheme,
    );
    let api = halves.split(rows[5]);
    button(frame, app, api[0], "[修改 API]", Action::ApiSetup);
    if !ready || inner.width >= 40 {
        button(frame, app, api[1], "[官网]", Action::OpenLink);
    } else {
        draw_line(frame, api[1], &muted("官网 F2"), palette().surface_base());
    }
    let toggles = halves.split(rows[6]);
    let notifications = crate::notifications::supported();
    button(
        frame,
        app,
        if notifications { toggles[0] } else { rows[6] },
        if app.mouse_enabled {
            "[鼠标：开]"
        } else {
            "[鼠标：关]"
        },
        Action::ToggleMouse,
    );
    if notifications {
        button(
            frame,
            app,
            toggles[1],
            if app.notifications.enabled {
                "[桌面通知：开]"
            } else {
                "[桌面通知：关]"
            },
            Action::ToggleNotifications,
        );
    }
    let (api_id, directory) = app.auth.config_summary();
    let proxy_line = match app.proxy.active_summary() {
        Some(summary) => format!("网络代理   已启用 {summary} · 按 p 或 F9 管理"),
        None => match crate::proxy::detect_env_proxy() {
            Some((var, parsed)) => format!(
                "网络代理   未启用（检测到 {var} {}:{} · 按 p 或 F9 一键导入）",
                parsed.server, parsed.port
            ),
            None => "网络代理   直连 · 按 p 或 F9 配置 SOCKS5 / HTTP / MTProto".into(),
        },
    };
    let lines = vec![
        Line::styled("账号连接", Style::default().fg(palette().accent)),
        Line::from(format!("API ID   {api_id}")),
        Line::from(proxy_line),
        muted("API Hash 已隐藏 · F3 修改 API 配置并重新连接"),
        muted("F2 打开 Telegram API 页面"),
        Line::from(""),
        Line::styled("本机数据", Style::default().fg(palette().accent)),
        Line::from(directory),
        muted("凭据和自动生成的密钥保存在 config.json，权限仅当前用户。"),
        Line::from(""),
        Line::styled("终端与诊断", Style::default().fg(palette().accent)),
        Line::from(format!("图片显示   {}", app.media.protocol_name)),
        Line::from(format!(
            "界面配色   {} · 按 t 或 TG_THEME 切换",
            palette().name
        )),
        Line::from(crate::terminal::summary()),
        Line::from(app.status.clone()),
        muted(app.tdlib_path.as_deref().unwrap_or("TDLib 尚未加载")),
    ];
    scrolling_text(frame, app, lines, rows[0], Pane::Modal);
}

pub(super) fn proxy_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let title = if app.proxy.form.is_some() {
        "新增代理 · SOCKS5 / HTTP / MTProto"
    } else {
        "代理设置（F9）"
    };
    let inner = modal(frame, app, centered(area, 72, 20), title);
    if let Some(form) = app.proxy.form.clone() {
        let field_height = if inner.height >= 16 { 3 } else { 1 };
        let rows = Layout::vertical([
            Constraint::Length(2),
            Constraint::Length(field_height),
            Constraint::Length(field_height),
            Constraint::Length(field_height),
            Constraint::Length(if form.kind == crate::proxy::ProxyKind::Mtproto {
                0
            } else {
                field_height
            }),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);
        let kind_cols = Layout::horizontal([
            Constraint::Length(10),
            Constraint::Length(6),
            Constraint::Min(10),
            Constraint::Length(6),
        ])
        .split(Rect::new(rows[0].x, rows[0].y, rows[0].width, 1));
        frame.render_widget(
            Paragraph::new("协议类型").style(Style::default().fg(if form.field == 0 {
                palette().accent
            } else {
                palette().muted
            })),
            kind_cols[0],
        );
        button(frame, app, kind_cols[1], "[‹]", Action::ProxyKindPrev);
        frame.render_widget(
            Paragraph::new(format!(" {} ", form.kind.label()))
                .alignment(Alignment::Center)
                .style(if form.field == 0 {
                    palette().selection().add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                        .fg(palette().text)
                        .add_modifier(Modifier::BOLD)
                }),
            kind_cols[2],
        );
        app.hit_targets.push((kind_cols[2], Target::ProxyField(0)));
        button(frame, app, kind_cols[3], "[›]", Action::ProxyKindNext);
        if rows[0].height >= 2 {
            frame.render_widget(
                Paragraph::new(
                    "支持粘贴完整代理链接（socks5:// / http:// / tg://proxy?...）自动填充",
                )
                .style(palette().muted_style()),
                Rect::new(rows[0].x, rows[0].y + 1, rows[0].width, 1),
            );
        }
        let draw_field = |frame: &mut Frame,
                          app: &mut App,
                          rect: Rect,
                          idx: usize,
                          label: &str,
                          value: &str,
                          cursor: usize,
                          masked: bool| {
            let focused = form.field == idx;
            let field_inner = if rect.height < 3 {
                let short = label.split('（').next().unwrap_or(label);
                let label_width = (text_width(short) as u16 + 1).min(rect.width / 2);
                draw_line(
                    frame,
                    Rect {
                        width: label_width,
                        ..rect
                    },
                    &Line::from(short),
                    if focused {
                        palette().selection()
                    } else {
                        palette().muted_style()
                    },
                );
                Rect {
                    x: rect.x + label_width,
                    width: rect.width - label_width,
                    ..rect
                }
            } else {
                let block = panel(label, focused);
                let inner = block.inner(rect);
                frame.render_widget(block, rect);
                inner
            };
            app.hit_targets.push((rect, Target::ProxyField(idx)));
            if focused {
                editor(
                    frame,
                    app,
                    field_inner,
                    Editor::Proxy(idx),
                    value,
                    cursor,
                    masked,
                );
            } else {
                let shown = if masked {
                    "•".repeat(value.chars().count())
                } else {
                    value.to_owned()
                };
                frame.render_widget(
                    Paragraph::new(crate::text::ellipsize(
                        &shown,
                        usize::from(field_inner.width),
                    )),
                    field_inner,
                );
            }
        };
        draw_field(
            frame,
            app,
            rows[1],
            1,
            "服务器地址（例如 127.0.0.1）",
            &form.server,
            form.server_cursor,
            false,
        );
        draw_field(
            frame,
            app,
            rows[2],
            2,
            "端口（例如 7890 / 1080 / 10808）",
            &form.port,
            form.port_cursor,
            false,
        );
        let user_label = if form.kind == crate::proxy::ProxyKind::Mtproto {
            "MTProto Secret（必填）"
        } else {
            "用户名（可选，无认证留空）"
        };
        draw_field(
            frame,
            app,
            rows[3],
            3,
            user_label,
            &form.user_or_secret,
            form.user_cursor,
            form.kind == crate::proxy::ProxyKind::Mtproto,
        );
        if form.kind != crate::proxy::ProxyKind::Mtproto && rows[4].height > 0 {
            draw_field(
                frame,
                app,
                rows[4],
                4,
                "密码（可选，已遮罩）",
                &form.password,
                form.password_cursor,
                true,
            );
        }
        if let Some(error) = form.error.as_deref().or(app.proxy.status.as_deref()) {
            let is_err = form.error.is_some() || app.proxy.status_error;
            frame.render_widget(
                Paragraph::new(crate::text::ellipsize(error, usize::from(rows[5].width))).style(
                    Style::default().fg(if is_err {
                        palette().error
                    } else {
                        palette().accent
                    }),
                ),
                rows[5],
            );
        }
        let btns = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(rows[6]);
        button(
            frame,
            app,
            btns[0],
            "[保存并启用 · Enter]",
            Action::ProxySubmit,
        );
        button(frame, app, btns[1], "[取消 · Esc]", Action::ProxyCancelForm);
        return;
    }

    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let env_hint = match crate::proxy::detect_env_proxy() {
        Some((name, parsed)) => format!(
            "检测到环境变量 {name} ({} {}:{})，按 e 一键导入；启动时设 TG_PROXY 可自动启用。",
            parsed.kind.label(),
            parsed.server,
            parsed.port
        ),
        None => "支持 SOCKS5 / HTTP / MTProto 代理；也可用 TG_PROXY=socks5://127.0.0.1:7890 启动。"
            .into(),
    };
    frame.render_widget(
        Paragraph::new(env_hint)
            .wrap(Wrap { trim: true })
            .style(palette().muted_style()),
        rows[0],
    );
    if app.proxy.entries.is_empty() {
        let msg = if app.proxy.loading {
            "正在读取 TDLib 代理配置…"
        } else {
            "尚未配置代理 · 按 a 手动新增，或按 e 导入环境变量代理"
        };
        empty(frame, rows[1], "当前使用直连", msg);
    } else {
        let visible = usize::from(rows[1].height).max(1);
        let selected = app
            .proxy
            .selected
            .min(app.proxy.entries.len().saturating_sub(1));
        let start = selected.saturating_sub(visible.saturating_sub(1));
        let count = app.proxy.entries.len();
        if count > visible {
            scrollbar(frame, app, rows[1], Pane::Modal, selected, count - 1);
        }
        for (row, (idx, entry)) in app
            .core
            .proxy
            .entries
            .iter()
            .enumerate()
            .skip(start)
            .take(visible)
            .enumerate()
        {
            let is_sel = idx == selected;
            let rect = Rect::new(
                rows[1].x,
                rows[1].y + row as u16,
                rows[1].width - u16::from(count > visible),
                1,
            );
            let dot = if entry.enabled { "●" } else { "○" };
            let ping = if entry.pinging {
                "测速中…".into()
            } else if let Some(ms) = entry.ping_ms {
                format!("{ms} ms")
            } else if let Some(err) = &entry.ping_error {
                err.clone()
            } else {
                "未测速".into()
            };
            let line = Line::from(vec![
                Span::styled(
                    if is_sel { "› " } else { "  " },
                    Style::default().fg(if is_sel {
                        palette().accent
                    } else {
                        palette().muted
                    }),
                ),
                Span::styled(
                    format!("{dot} "),
                    Style::default().fg(if entry.enabled {
                        palette().accent
                    } else {
                        palette().muted
                    }),
                ),
                Span::styled(
                    format!("{} {}:{}", entry.kind.label(), entry.server, entry.port),
                    Style::default().add_modifier(if entry.enabled || is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
                ),
                Span::styled(
                    format!("  ·  {ping}"),
                    Style::default().fg(if is_sel {
                        palette().text
                    } else {
                        palette().muted
                    }),
                ),
            ]);
            frame.render_widget(
                Paragraph::new(line).style(if is_sel {
                    palette().selection()
                } else {
                    palette().surface_base()
                }),
                rect,
            );
            app.hit_targets.push((rect, Target::ProxyEntry(idx)));
        }
    }
    if let Some(status) = &app.proxy.status {
        frame.render_widget(
            Paragraph::new(crate::text::ellipsize(status, usize::from(rows[2].width))).style(
                Style::default().fg(if app.proxy.status_error {
                    palette().error
                } else {
                    palette().accent
                }),
            ),
            rows[2],
        );
    }
    let btns = Layout::horizontal([
        Constraint::Percentage(18),
        Constraint::Percentage(22),
        Constraint::Percentage(18),
        Constraint::Percentage(14),
        Constraint::Percentage(14),
        Constraint::Percentage(14),
    ])
    .split(rows[3]);
    button(frame, app, btns[0], "[新增·a]", Action::ProxyAdd);
    button(frame, app, btns[1], "[导环境·e]", Action::ProxyImportEnv);
    button(frame, app, btns[2], "[启停·⏎]", Action::ProxyToggle);
    button(frame, app, btns[3], "[测速·t]", Action::ProxyPing);
    button(frame, app, btns[4], "[删·d]", Action::ProxyDelete);
    button(frame, app, btns[5], "[直连·0]", Action::ProxyDisableAll);
}

pub(super) fn instant_view_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    use crate::instant_view::{Kind, State};

    let inner = modal(frame, app, centered(area, 84, area.height), "即时阅读");
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
    let footer = Layout::horizontal([Constraint::Min(1), Constraint::Length(9)]).split(rows[1]);
    frame
        .buffer_mut()
        .set_style(rows[1], palette().surface_base());
    button(
        frame,
        app,
        footer[0],
        "[在浏览器打开]",
        Action::OpenInstantViewBrowser,
    );
    button(frame, app, footer[1], "[关闭]", Action::CloseInstantView);
    let Some(reader) = &mut app.instant_view else {
        return;
    };
    let body = rows[0];
    reader.page = usize::from(body.height).max(1);
    let article = match &reader.state {
        State::Loading => {
            empty(frame, body, "正在加载…", "o 在浏览器打开");
            return;
        }
        State::Failed => {
            empty(frame, body, "无法加载即时阅读", "按 o 在浏览器打开");
            return;
        }
        State::Ready(article) => article,
    };

    // Reserve a column for the scrollbar so resizing never changes wrapping twice.
    let width = usize::from(body.width.saturating_sub(1)).max(1);
    let block_layout = |block: &crate::instant_view::Block| {
        let indent = (usize::from(block.indent) * 2).min(width / 3);
        let bar = 2 * usize::from(matches!(block.kind, Kind::Quote | Kind::Code));
        (indent, width.saturating_sub(indent + bar).max(1))
    };
    let skips_gap = |kind: Kind| matches!(kind, Kind::Divider | Kind::Code | Kind::Muted);
    let total: usize = article
        .blocks
        .iter()
        .map(|block| {
            text::row_count(&block.text, block_layout(block).1)
                + usize::from(!skips_gap(block.kind))
        })
        .sum::<usize>()
        + usize::from(article.partial);
    reader.max_scroll = total.saturating_sub(reader.page);
    reader.scroll = reader.scroll.min(reader.max_scroll);
    let top = reader.scroll;
    let end = top + reader.page;
    let max_scroll = reader.max_scroll;
    let mut index = 0;
    for block in &article.blocks {
        if index >= end {
            break;
        }
        let (indent, wrap_width) = block_layout(block);
        let (prefix, style) = match block.kind {
            Kind::Title => (
                "",
                Style::default()
                    .fg(palette().accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Kind::Heading => (
                "",
                Style::default()
                    .fg(palette().incoming)
                    .add_modifier(Modifier::BOLD),
            ),
            Kind::Muted => ("", palette().muted_style()),
            Kind::Quote => ("┃ ", palette().muted_style()),
            Kind::Code => ("┃ ", palette().surface_base().fg(palette().incoming)),
            Kind::Divider => ("", Style::default().fg(palette().border)),
            Kind::Body => ("", Style::default().fg(palette().text)),
        };
        text::scan_rows(&block.text, wrap_width, |row| {
            if (top..end).contains(&index) {
                let y = body.y + (index - top) as u16;
                let line = if matches!(block.kind, Kind::Divider) {
                    Line::raw("─".repeat(wrap_width))
                } else {
                    Line::from(vec![
                        Span::raw(prefix),
                        Span::raw(&block.text[row.start..row.end]),
                    ])
                };
                draw_line(
                    frame,
                    Rect::new(body.x + indent as u16, y, (width - indent) as u16, 1),
                    &line,
                    style,
                );
            }
            index += 1;
        });
        index += usize::from(!skips_gap(block.kind));
    }
    if article.partial && (top..end).contains(&index) {
        let rect = Rect::new(body.x, body.y + (index - top) as u16, width as u16, 1);
        draw_line(
            frame,
            rect,
            &muted("内容未完整显示 · o 在浏览器打开"),
            Style::default(),
        );
    }
    scrollbar(frame, app, body, Pane::Modal, top, max_scroll);
}

pub(super) fn inline_picker_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let inner = modal(frame, app, centered(area, 60, 16), "Bot 按钮");
    let Some(picker) = &app.inline_picker else {
        return;
    };
    let Some(message) = app
        .active_messages()
        .iter()
        .find(|message| message.id == picker.message)
    else {
        empty(frame, inner, "消息已移出当前窗口", "Esc 关闭");
        return;
    };
    let count = message.inline_buttons().count();
    if count == 0 {
        empty(frame, inner, "按钮已更新", "Esc 关闭");
        return;
    }
    let selected = picker.selected.min(count - 1);
    let overflow = count > usize::from(inner.height);
    let start = selected
        .saturating_add(1)
        .saturating_sub(usize::from(inner.height));
    let mut targets = Vec::new();
    for (index, (row, col, button)) in message
        .inline_buttons()
        .enumerate()
        .skip(start)
        .take(usize::from(inner.height))
    {
        let rect = Rect::new(
            inner.x,
            inner.y + (index - start) as u16,
            inner.width - u16::from(overflow),
            1,
        );
        let style = if index == selected {
            palette().selection()
        } else {
            palette().surface_base()
        };
        let label = inline_label(button, inner.width.saturating_sub(2));
        let line = Line::from(vec![
            Span::raw(if index == selected { "› " } else { "  " }),
            Span::raw(label),
        ]);
        draw_line(frame, rect, &line, style);
        targets.push((rect, Target::InlineButton(message.id, row, col)));
    }
    app.hit_targets.extend(targets);
    if overflow {
        scrollbar(frame, app, inner, Pane::Modal, selected, count - 1);
    }
}

pub(super) fn link_picker_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let Some(picker) = &app.link_picker else {
        return;
    };
    let items = picker.items.clone();
    let selected = picker.selected.min(items.len().saturating_sub(1));
    let inner = modal(frame, app, centered(area, 64, 16), "消息中的链接与 @提及");
    let visible = usize::from(inner.height).max(1);
    let start = selected.saturating_sub(visible.saturating_sub(1));
    if items.len() > visible {
        scrollbar(frame, app, inner, Pane::Modal, selected, items.len() - 1);
    }
    let inner = Rect {
        width: inner.width - u16::from(items.len() > visible),
        ..inner
    };
    for (row, (idx, item)) in items
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .enumerate()
    {
        let is_sel = idx == selected;
        let rect = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
        let label = match item {
            crate::store::LinkItem::Url(url) => format!("浏览器 · {url}"),
            crate::store::LinkItem::InstantView(url) => format!("阅读全文 · {url}"),
            crate::store::LinkItem::Mention(handle) => format!("@ {handle} · 打开会话"),
            crate::store::LinkItem::Tag(tag) => format!("搜索 · {tag}"),
        };
        let line = Line::from(vec![
            Span::styled(
                if is_sel { "› " } else { "  " },
                Style::default().fg(if is_sel {
                    palette().accent
                } else {
                    palette().muted
                }),
            ),
            Span::raw(crate::text::ellipsize(
                &label,
                usize::from(inner.width.saturating_sub(2)),
            )),
        ]);
        draw_line(
            frame,
            rect,
            &line,
            if is_sel {
                palette().selection()
            } else {
                palette().surface_base()
            },
        );
        app.hit_targets.push((rect, Target::LinkEntry(idx)));
    }
}

pub(super) fn topics_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let topics = app
        .store
        .active_chat
        .and_then(|id| app.store.chat(id))
        .map(|chat| chat.topics.clone())
        .unwrap_or_default();
    let inner = modal(
        frame,
        app,
        centered(area, 56, 18),
        "群组话题（Forum Topics）",
    );
    if topics.is_empty() {
        empty(
            frame,
            inner,
            "正在加载话题列表…",
            "若该群暂无话题，按 Esc 返回",
        );
        return;
    }
    let visible = usize::from(inner.height).max(1);
    let selected = app.topic_cursor.min(topics.len().saturating_sub(1));
    let start = selected.saturating_sub(visible.saturating_sub(1));
    if topics.len() > visible {
        scrollbar(frame, app, inner, Pane::Modal, selected, topics.len() - 1);
    }
    let inner = Rect {
        width: inner.width - u16::from(topics.len() > visible),
        ..inner
    };
    for (row, (idx, topic)) in topics
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .enumerate()
    {
        let is_sel = idx == selected;
        let rect = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
        let pin = if topic.pinned { "★ " } else { "" };
        let closed = if topic.closed { " [已关闭]" } else { "" };
        let unread = if topic.unread > 0 {
            format!(" ({})", topic.unread)
        } else {
            String::new()
        };
        let line = Line::from(vec![
            Span::styled(
                if is_sel { "› " } else { "  " },
                Style::default().fg(if is_sel {
                    palette().accent
                } else {
                    palette().muted
                }),
            ),
            Span::styled(
                format!("# {pin}{}{closed}", topic.title),
                Style::default().add_modifier(if is_sel {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            ),
            Span::styled(unread, Style::default().fg(palette().accent)),
        ]);
        draw_line(
            frame,
            rect,
            &line,
            if is_sel {
                palette().selection()
            } else {
                palette().surface_base()
            },
        );
        app.hit_targets.push((rect, Target::TopicEntry(idx)));
    }
}

pub(super) fn folders_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let inner = modal(frame, app, centered(area, 44, 20), "Telegram 分组");
    let lists = app.store.chat_lists();
    let visible = usize::from(inner.height).max(1);
    app.modal_visible = visible;
    app.folder_cursor = app.folder_cursor.min(lists.len().saturating_sub(1));
    let max_scroll = lists.len().saturating_sub(visible);
    let mut scroll = usize::from(app.modal_scroll).min(max_scroll);
    if app.folder_cursor < scroll {
        scroll = app.folder_cursor;
    } else if app.folder_cursor >= scroll + visible {
        scroll = app.folder_cursor + 1 - visible;
    }
    app.modal_scroll = scroll as u16;
    let has_scroll = max_scroll > 0 && inner.width >= 4;
    let list_width = if has_scroll {
        inner.width.saturating_sub(1)
    } else {
        inner.width
    };
    for (row, (abs_index, (list, name))) in lists
        .iter()
        .enumerate()
        .skip(scroll)
        .take(visible)
        .enumerate()
    {
        let focused = abs_index == app.folder_cursor;
        let active = *list == app.store.selected_list;
        let pressed = app
            .mouse_press
            .is_some_and(|(_, target)| target == Target::Folder(*list));
        let row_rect = Rect::new(inner.x, inner.y + row as u16, list_width, 1);
        let row_style = if focused || pressed {
            palette().selection()
        } else {
            palette().surface_base()
        };
        let prefix = if focused { "› " } else { "  " };
        let dot = if active { "● " } else { "○ " };
        let name_text = crate::text::ellipsize(name, usize::from(list_width.saturating_sub(4)));
        let line = Line::from(vec![
            Span::styled(
                prefix,
                Style::default().fg(if focused {
                    palette().accent
                } else {
                    palette().muted
                }),
            ),
            Span::styled(
                dot,
                Style::default()
                    .fg(if active {
                        palette().accent
                    } else {
                        palette().muted
                    })
                    .add_modifier(if active {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled(
                name_text,
                if active {
                    Style::default()
                        .fg(palette().accent)
                        .add_modifier(Modifier::BOLD)
                } else if focused {
                    Style::default()
                        .fg(palette().text)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(palette().text)
                },
            ),
        ]);
        frame.render_widget(Paragraph::new(line).style(row_style), row_rect);
        app.hit_targets.push((row_rect, Target::Folder(*list)));
    }
    if has_scroll {
        scrollbar(frame, app, inner, Pane::Modal, scroll, max_scroll);
    }
}
pub(super) fn choice_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let c = app.choice.as_ref().unwrap();
    let title = c.title.clone();
    let labels = c.labels(app, usize::from(area.width.min(72).saturating_sub(6)));
    let selected = c.selected.min(labels.len() - 1);
    let inner = modal(
        frame,
        app,
        centered(area, 72, labels.len() as u16 + 4),
        &title,
    );
    let start = (selected + 1).saturating_sub(inner.height as usize);
    for (row, (i, label)) in labels
        .iter()
        .enumerate()
        .skip(start)
        .take(inner.height as usize)
        .enumerate()
    {
        let r = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
        draw_line(
            frame,
            r,
            &Line::from(format!(" {}", label)),
            if selected == i {
                palette().selection()
            } else {
                palette().surface_base()
            },
        );
        app.hit_targets
            .push((r, Target::Command(Action::Choose(i))))
    }
}
pub(super) fn forward_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let area = centered(area, 60, 22);
    let title = if app.forward_many && !app.multi_select.is_empty() {
        format!("转发 {} 条消息到…", app.multi_select.len())
    } else {
        "转发到…".into()
    };
    let inner = modal(frame, app, area, &title);
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let query = &app.forward.query;
    let pos = crate::text::cursor(query, app.forward.cursor);
    let display = format!("搜索 {}▏{}", &query[..pos], &query[pos..]);
    draw_line(
        frame,
        rows[0],
        &Line::from(display),
        palette().surface_base(),
    );
    let halves =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(rows[1]);
    button(
        frame,
        app,
        halves[0],
        if app.forward.copy {
            "[●] 隐藏发送者 F5"
        } else {
            "[ ] 隐藏发送者 F5"
        },
        Action::ForwardCopy,
    );
    button(
        frame,
        app,
        halves[1],
        if app.forward.strip {
            "[●] 去掉说明 F8"
        } else {
            "[ ] 去掉说明 F8"
        },
        Action::ForwardStrip,
    );
    chat_list(frame, app, rows[2], true, false);
    let prompt = app.batch_prompt().unwrap_or_else(|| "[确认转发]".into());
    button(frame, app, rows[3], &prompt, Action::Confirm);
}
pub(super) fn delete_confirm_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let inner = modal(frame, app, centered(area, 56, 9), "删除消息");
    let prompt = if app.confirm_delete_many && !app.multi_select.is_empty() {
        format!("确认删除选中的 {} 条消息？", app.multi_select.len())
    } else {
        "确认删除这条消息？".into()
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(""),
            Line::from(prompt),
            muted(app.batch_prompt().unwrap_or_else(|| {
                let scope = if app.delete_revoke {
                    "为双方删除"
                } else {
                    "仅为自己删除"
                };
                let hint = if app.delete_toggle {
                    " · Tab 切换范围"
                } else {
                    ""
                };
                format!("{scope}，删除后无法撤销。{hint}")
            })),
            Line::from(""),
            Line::from(""),
        ])
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true }),
        inner,
    );
    let row = Rect::new(inner.x, inner.bottom().saturating_sub(2), inner.width, 1);
    let cols =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(row);
    button(frame, app, cols[0], "[删除]", Action::Confirm);
    button(frame, app, cols[1], "[取消]", Action::Cancel);
}
