use super::*;

/// Computes a proportional Telegram-style inline bounding box `(width, height)`
/// so portrait screenshots, square memes, and landscape photos preserve their
/// natural aspect ratio without abrupt layout shifts.
pub(crate) fn fit_media_box(src_w: u32, src_h: u32, sticker: bool) -> (f32, f32) {
    if sticker {
        if src_w == 0 || src_h == 0 {
            return (152., 152.);
        }
        let fw = src_w as f32;
        let fh = src_h as f32;
        let scale = (156. / fw).min(156. / fh);
        return (
            (fw * scale).clamp(84., 156.).round(),
            (fh * scale).clamp(84., 156.).round(),
        );
    }
    if src_w == 0 || src_h == 0 {
        return (276., 156.);
    }
    let fw = src_w as f32;
    let fh = src_h as f32;
    let max_w = 280.;
    let max_h = 320.;
    let scale = (max_w / fw).min(max_h / fh);
    (
        (fw * scale).clamp(124., max_w).round(),
        (fh * scale).clamp(96., max_h).round(),
    )
}

pub(super) fn card(
    b: Bridge,
    s: &CoreState,
    m: &Message,
    media: &MediaRef,
    index: usize,
    range: Memo<Range>,
    tile: bool,
) -> AnyElement {
    let id = m.id;
    if media.kind.is_inline_image() {
        let file = media.file_id;
        let detail = media.detail_file().0;
        let animated = media.kind == MediaKind::Animation;
        let sticker = media.kind == MediaKind::Sticker;
        let (meta_w, meta_h) = if m.info.media_aspect > 0 {
            (u32::from(m.info.media_aspect), 64)
        } else {
            (0, 0)
        };
        let (default_w, default_h) = if tile {
            (136., 136.)
        } else {
            fit_media_box(meta_w, meta_h, sticker)
        };
        // Album thumbnails beyond the two hot frames share the decoder queue.
        // Unmount the owned tile when it leaves the viewport.
        if tile && let Some(path) = media.path.clone() {
            let tiles = use_context::<VisibleTiles>().unwrap().0;
            return view()
                .test_id(&format!("preview-{id}"))
                .w(px(default_w))
                .h(px(default_h))
                .bg(FIELD)
                .rounded_lg()
                .overflow_hidden()
                .on_press(move || b.dispatch(Cmd::OpenMediaPreview(id)))
                .child(when(
                    move || {
                        !b.tiles_paused.get()
                            && range
                                .get()
                                .is_some_and(|(lo, hi)| (lo..=hi).contains(&index))
                            && tiles.with(|v| v.contains(&file))
                    },
                    move || {
                        let key = (
                            file,
                            136,
                            136,
                            teleaf_core::media::View {
                                inline: true,
                                ..Default::default()
                            },
                        );
                        let src = b.tile_source(key, path.clone());
                        dynamic(move || {
                            src.get().map(|src| {
                                image(src)
                                    .w_full()
                                    .h_full()
                                    .object_fit(nsh_core::ResizeMode::Cover)
                                    .rounded_lg()
                                    .test_id(&format!("thumbnail-{id}"))
                            })
                        })
                    },
                ))
                .into_element();
        }
        let label = if s.failed_files.contains(&file) {
            "重试预览"
        } else if sticker {
            "贴纸"
        } else if animated {
            "载入动图…"
        } else {
            "载入图片…"
        };
        return view()
            .test_id(&format!("preview-{id}"))
            .on_press(move || b.dispatch(Cmd::OpenMediaPreview(id)))
            .child(dynamic(move || {
                if let Some((lo, hi)) = range.get()
                    && (lo..=hi).contains(&index)
                    && let Some(src) = (if animated {
                        b.media(|e| {
                            e.inline_frame(detail).map(|(data, (fw, fh))| {
                                nsh_core::element::ImageSrc::rgba(fw, fh, data.to_vec())
                            })
                        })
                    } else {
                        None
                    })
                    .or_else(|| media_viewer::inline_pixels(b, file))
                {
                    // Always use `(default_w, default_h)` derived from TDLib metadata so
                    // virtual-list cells never change height when recycling pixels in/out.
                    let (w, h) = (default_w, default_h);
                    let img = image(src)
                        .test_id(&format!("thumbnail-{id}"))
                        .object_fit(if sticker {
                            nsh_core::ResizeMode::Contain
                        } else {
                            nsh_core::ResizeMode::Cover
                        })
                        .w(px(w))
                        .max_w(percentage(1.))
                        .h(px(h));
                    if sticker {
                        return img.into_element();
                    }
                    let mut box_view = view()
                        .w(px(w))
                        .max_w(percentage(1.))
                        .h(px(h))
                        .rounded_xl()
                        .overflow_hidden()
                        .child(img.rounded_xl());
                    if animated {
                        box_view = box_view.child(
                            view()
                                .absolute()
                                .top(px(8.))
                                .left(px(8.))
                                .px_2()
                                .py(px(2.))
                                .rounded_md()
                                .bg(nsh_core::color::rgba(0x00000088))
                                .child(
                                    text("GIF")
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(AVATAR_INK),
                                ),
                        );
                    }
                    return box_view.into_element();
                }
                view()
                    .w(px(default_w))
                    .max_w(percentage(1.))
                    .h(px(default_h))
                    .rounded_xl()
                    .bg(if sticker { PILL_BG } else { FIELD })
                    .items_center()
                    .justify_center()
                    .child(note(label))
                    .into_element()
            }))
            .into_element();
    }

    let (file, path) = media.detail_file();
    let (kind_label, kind_icon) = match media.kind {
        MediaKind::Voice => ("语音消息", Icon::Mic),
        MediaKind::Video => ("视频", Icon::Play),
        _ => ("文件", Icon::File),
    };
    let meta = m.info.extras().media_meta.as_ref();
    let busy = s.large_file_pending(file) || meta.is_some_and(|d| d.downloading);
    let ready = path.is_some();
    let action_label = if ready {
        "打开"
    } else if busy {
        "取消下载"
    } else if s.failed_files.contains(&file) {
        "重试"
    } else {
        "下载"
    };
    let name = meta
        .filter(|d| !d.file_name.is_empty())
        .map(|d| d.file_name.clone())
        .unwrap_or_else(|| kind_label.to_owned());
    let sub = meta
        .map(|d| {
            if media.kind == MediaKind::Voice && d.duration_secs > 0 {
                format!(
                    "{}:{:02} · {}",
                    d.duration_secs / 60,
                    d.duration_secs % 60,
                    teleaf_core::attachments::display_size(d.size_bytes)
                )
            } else if busy || d.downloaded_bytes > 0 {
                format!(
                    "{} / {}",
                    teleaf_core::attachments::display_size(d.downloaded_bytes),
                    teleaf_core::attachments::display_size(d.size_bytes)
                )
            } else {
                teleaf_core::attachments::display_size(d.size_bytes)
            }
        })
        .unwrap_or_else(|| kind_label.to_owned());

    let trigger = move || {
        if ready {
            select(b, id, Action::OpenExternal)
        } else if busy {
            b.dispatch(Cmd::CancelFileDownload(file))
        } else {
            b.dispatch(Cmd::RequestFileDownload(file))
        }
    };
    let circle_icon = if ready {
        kind_icon
    } else if busy {
        Icon::Close
    } else {
        Icon::Down
    };
    let mut info_col = view()
        .flex_1()
        .min_w(px(0.))
        .gap(px(2.))
        .child(
            text(name)
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .truncate(),
        )
        .child(note(sub).truncate());
    if let Some(meta) = meta.filter(|d| busy && !ready && d.size_bytes > 0) {
        let progress = meta.downloaded_bytes.min(meta.size_bytes) as f32 / meta.size_bytes as f32;
        info_col = info_col.child(
            view()
                .bg(FIELD)
                .h(px(4.))
                .rounded_full()
                .overflow_hidden()
                .test_id("download-progress")
                .child(view().bg(BRAND).w(percentage(progress)).h_full()),
        );
    }

    row()
        .min_w(px(192.))
        .gap_2()
        .py_1()
        .child(
            view()
                .w(px(40.))
                .h(px(40.))
                .flex_none()
                .rounded_full()
                .bg(BRAND)
                .items_center()
                .justify_center()
                .on_press(trigger)
                .child(icon_sized(circle_icon, 18., ON_BRAND)),
        )
        .child(info_col)
        .child(button(action_label, trigger))
        .into_element()
}
