use super::*;

pub(super) fn inline_media_view(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    media: &MediaRef,
    full_height: u16,
    skip: u16,
) {
    // Pause hidden inline images behind media overlays, and skip native terminal
    // graphics protocols behind any modal so placements cannot bleed over borders.
    if app.preview_message.is_some()
        || app.sticker_picker
        || app.attachments.is_some()
        || (app.has_overlay() && app.media.protocol_name != "Halfblocks")
    {
        return;
    }
    let size = Size::new(area.width, full_height);
    if media.kind == MediaKind::Animation
        && app.window_focused
        && !app.has_overlay()
        && let (detail_id, Some(detail_path)) = media.detail_file()
        && detail_id > 0
        && let Some(image) = app
            .media
            .inline_animation_view(detail_id, detail_path, size)
    {
        frame.render_widget(
            SlicedImage::new(image, SignedPosition::from((0, -(skip as i16)))),
            area,
        );
        finish_sixel(frame, area, &app.media.protocol_name);
        return;
    }
    let Some(path) = &media.path else {
        let label = match media.kind {
            MediaKind::Sticker => "[贴纸]",
            MediaKind::Animation => "[GIF]",
            MediaKind::Video => "[视频]",
            MediaKind::VideoNote => "[圆形视频]",
            _ => "[图片]",
        };
        let detail_id = media.detail.as_ref().map_or(0, |detail| detail.file_id);
        frame.render_widget(
            Paragraph::new(format!(
                "{label} {}",
                if media.file_id == 0 {
                    if detail_id > 0 && app.requested_files.contains(&detail_id) {
                        "↓ 正在下载动图…"
                    } else if detail_id > 0 && app.failed_files.contains(&detail_id) {
                        "下载失败 · 点击重试"
                    } else {
                        "点击预览动图"
                    }
                } else if app.failed_files.contains(&media.file_id) {
                    "下载失败 · 点击重试"
                } else if app.requested_files.contains(&media.file_id) {
                    "↓ 正在下载 · 点击查看"
                } else {
                    "↓ 加载图片 · 点击查看"
                }
            ))
            .style(palette().muted_style())
            .wrap(Wrap { trim: true }),
            area,
        );
        return;
    };
    app.media.request_inline(media.file_id, path, size);
    if let Some(image) = app.media.get_inline(media.file_id, size) {
        frame.render_widget(
            SlicedImage::new(image, SignedPosition::from((0, -(skip as i16)))),
            area,
        );
        finish_sixel(frame, area, &app.media.protocol_name);
    } else {
        let label = match media.kind {
            MediaKind::Sticker => "[贴纸]",
            MediaKind::Animation => "[GIF]",
            MediaKind::Video => "[视频]",
            MediaKind::VideoNote => "[圆形视频]",
            _ => "[图片]",
        };
        frame.render_widget(
            Paragraph::new(format!(
                "{label} {}",
                if app.media.inline_failed(media.file_id, size) {
                    "无法预览 · 按 o 系统打开"
                } else {
                    "准备中 · 点击查看"
                }
            ))
            .style(palette().muted_style()),
            area,
        );
    }
}

pub(super) fn finish_sixel(frame: &mut Frame, area: Rect, protocol: &str) {
    if protocol != "Sixel" || area.is_empty() {
        return;
    }
    let next_column = area.x.saturating_add(2).min(frame.area().right());
    if let Some(cell) = frame.buffer_mut().cell_mut((area.x, area.y))
        && cell.symbol().contains("\x1bP")
    {
        // Sixel can leave the physical cursor on another row. Ratatui treats
        // this payload as one cell; adjacent text must start at that next cell.
        let mut payload = cell.symbol().to_owned();
        use std::fmt::Write;
        let _ = write!(payload, "\x1b[{};{next_column}H", area.y + 1);
        cell.set_symbol(&payload);
    }
}

pub(super) fn animation_view(frame: &mut Frame, app: &mut App, area: Rect, media: MediaRef) {
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(area);
    let viewport = centered(rows[0], 160, 60);
    let size = Size::new(viewport.width, viewport.height);
    let (file, path) = media.detail_file();
    let mut playing = false;
    let hint = if !app.window_focused {
        "动图已停止 · o 用系统程序打开"
    } else if let Some(path) = path {
        if let Some(image) = app.media.animation_view(file, path, size) {
            let image_area = centered(viewport, image.size().width, image.size().height);
            frame.render_widget(Image::new(image).allow_clipping(true), image_area);
            finish_sixel(frame, image_area, &app.media.protocol_name);
            playing = true;
        }
        app.media.animation.hint()
    } else if app.failed_files.contains(&file) {
        "下载失败 · 关闭后按 v 重试"
    } else {
        "正在下载动图…"
    };
    if !playing {
        let view = crate::media::View {
            preview: true,
            ..Default::default()
        };
        if let Some(path) = &media.path {
            app.media.request_view(media.file_id, path, size, view);
        }
        if let Some(image) = app.media.get_view(media.file_id, size, view) {
            let image_area = centered(viewport, image.size().width, image.size().height);
            frame.render_widget(Image::new(image).allow_clipping(true), image_area);
            finish_sixel(frame, image_area, &app.media.protocol_name);
        } else {
            empty(frame, rows[0], "[GIF]", "");
        }
    }
    draw_line(frame, rows[1], &muted(hint), palette().base());
}

pub(super) fn media_view(frame: &mut Frame, app: &mut App, area: Rect, media: Option<MediaRef>) {
    let Some(mut media) = media else {
        empty(frame, area, "没有可预览的媒体", "Esc 返回");
        return;
    };
    let thumbnail_id = media.file_id;
    let thumbnail_path = media.path.clone();
    let preview = app.preview_message.is_some();
    if preview
        && let Some(detail) = &media.detail
        && detail.path.is_some()
    {
        media.file_id = detail.file_id;
        media.path = detail.path.clone();
    }
    let Some(path) = media.path else {
        empty(frame, area, "正在下载…", "下载完成后自动显示");
        return;
    };
    if !matches!(media.kind, MediaKind::Photo | MediaKind::Sticker) {
        empty(frame, area, "文件已下载", "按 o 用系统程序打开");
        return;
    }
    let viewport = centered(area, 160, 60);
    let size = Size::new(viewport.width, viewport.height);
    let view = if preview {
        crate::media::View {
            preview: true,
            ..app.preview_view
        }
    } else {
        crate::media::View::default()
    };
    if preview {
        app.media.request_view(media.file_id, &path, size, view);
        // Keep the thumbnail on screen until the detailed version is encoded.
        if media.file_id != thumbnail_id
            && app.media.get_view(media.file_id, size, view).is_none()
            && let Some(path) = &thumbnail_path
        {
            app.media.request_view(thumbnail_id, path, size, view);
        }
    } else {
        app.media.request(media.file_id, &path, size);
    }
    let image = if preview {
        let ready = app.media.get_view(media.file_id, size, view).is_some();
        app.media
            .get_view(if ready { media.file_id } else { thumbnail_id }, size, view)
    } else {
        app.media.get(media.file_id, size)
    };
    if let Some(image) = image {
        let image_area = centered(viewport, image.size().width, image.size().height);
        frame.render_widget(Image::new(image).allow_clipping(true), image_area);
        finish_sixel(frame, image_area, &app.media.protocol_name);
        if preview {
            app.hit_targets
                .push((image_area, Target::Image(image_area)));
        }
    } else if let Some(error) = &app.media.last_error {
        if preview {
            app.hit_targets.push((viewport, Target::Image(viewport)));
        }
        empty(frame, area, "无法预览图片", error);
    } else {
        if preview {
            app.hit_targets.push((viewport, Target::Image(viewport)));
        }
        empty(
            frame,
            area,
            "正在准备图片…",
            "不支持图片的终端会自动使用字符预览",
        );
    }
}

pub(super) fn preview_dialog(frame: &mut Frame, app: &mut App, area: Rect) {
    let Some(id) = app.preview_message else {
        return;
    };
    let title = if crate::interaction::zoomable(app) {
        format!(
            "媒体预览 · {:.1}×",
            f32::from(app.preview_view.zoom) / 100.0
        )
    } else {
        "媒体预览".into()
    };
    let inner = modal(frame, app, area, &title);
    let media = app
        .active_messages()
        .iter()
        .find(|message| message.id == id && !app.media_hidden(message))
        .and_then(|message| message.media.clone());
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
    let zoomable = media
        .as_ref()
        .is_some_and(|m| matches!(m.kind, MediaKind::Photo | MediaKind::Sticker));
    match media {
        Some(media) if media.kind == MediaKind::Animation => {
            animation_view(frame, app, rows[0], media)
        }
        media => {
            app.media.stop_animation();
            media_view(frame, app, rows[0], media);
        }
    }
    if zoomable {
        if rows[1].width >= 48 {
            let tools = Layout::horizontal([
                Constraint::Length(5),
                Constraint::Length(5),
                Constraint::Length(5),
                Constraint::Min(8),
                Constraint::Min(10),
                Constraint::Min(8),
                Constraint::Length(5),
            ])
            .split(rows[1]);
            for (rect, label, action) in [
                (tools[0], "[‹]", Action::PreviewPrev),
                (tools[1], "[−]", Action::ZoomOut),
                (tools[2], "[+]", Action::ZoomIn),
                (tools[3], "[复位]", Action::ZoomReset),
                (tools[4], "[另存为]", Action::SaveFileAs),
                (tools[5], "[打开]", Action::OpenExternal),
                (tools[6], "[›]", Action::PreviewNext),
            ] {
                button(frame, app, rect, label, action);
            }
        } else {
            let tools = Layout::horizontal([
                Constraint::Percentage(20),
                Constraint::Percentage(20),
                Constraint::Percentage(30),
                Constraint::Percentage(30),
            ])
            .split(rows[1]);
            for (rect, label, action) in [
                (tools[0], "[−]", Action::ZoomOut),
                (tools[1], "[+]", Action::ZoomIn),
                (tools[2], "[另存为]", Action::SaveFileAs),
                (tools[3], "[打开]", Action::OpenExternal),
            ] {
                button(frame, app, rect, label, action);
            }
        }
    } else {
        let tools = Layout::horizontal([
            Constraint::Length(4),
            Constraint::Ratio(1, 2),
            Constraint::Ratio(1, 2),
            Constraint::Length(4),
        ])
        .split(rows[1]);
        button(frame, app, tools[0], "[‹]", Action::PreviewPrev);
        button(frame, app, tools[1], "[另存为]", Action::SaveFileAs);
        button(frame, app, tools[2], "[打开]", Action::OpenExternal);
        button(frame, app, tools[3], "[›]", Action::PreviewNext);
    }
}
