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
    m: &Message,
    media: &MediaRef,
    index: usize,
    range: Memo<Range>,
    tile_size: Option<(f32, f32)>,
) -> AnyElement {
    let id = m.id;
    if media.kind.is_inline_image() || matches!(media.kind, MediaKind::Video | MediaKind::VideoNote)
    {
        let file = media.file_id;
        let detail = media.detail_file().0;
        let animated = media.kind == MediaKind::Animation;
        let sticker = is_sticker(m, media);
        let video_note = media.kind == MediaKind::VideoNote;
        let video = matches!(media.kind, MediaKind::Video | MediaKind::VideoNote);
        let (w, h) = if video_note {
            (200., 200.)
        } else if let Some(dims) = tile_size {
            dims
        } else if m.info.media_aspect > 0 {
            fit_media_box(u32::from(m.info.media_aspect), 64, sticker)
        } else {
            fit_media_box(0, 0, sticker)
        };
        let meta = m
            .info
            .extras()
            .media_meta
            .as_ref()
            .map(|m| (m.duration_secs, m.size_bytes));
        let mut container = view()
            .test_id(&format!(
                "{}-{id}",
                if video_note { "videonote" } else { "preview" }
            ))
            .w(px(w))
            .max_w(percentage(1.))
            .h(px(h))
            .rounded(px(if video_note {
                100.
            } else if tile_size.is_some() {
                6.
            } else {
                12.
            }))
            .overflow_hidden()
            .items_center()
            .justify_center();
        if !sticker {
            container = container.bg(FIELD);
        }
        // Do not even mount an image/video surface behind the cover: the
        // browser cache may already have this file from another message.
        if m.info.extras().media_spoiler && b.read(D::default(), |s| s.media_hidden(m)) {
            return container
                .test_id(&format!("media-spoiler-{id}"))
                .bg(FIELD)
                .on_press(move || select(b, id, Action::ToggleMediaSpoiler))
                .child(
                    text("••••  点击查看剧透")
                        .text_color(ACCENT)
                        .text_size(px(13.)),
                )
                .into_element();
        }
        let kind = if sticker {
            "贴纸"
        } else if animated {
            "动图"
        } else {
            "图片"
        };
        let visible = computed(move || {
            !b.tiles_paused.get()
                && range
                    .get()
                    .is_some_and(|(lo, hi)| (lo..=hi).contains(&index))
        });
        let playing = computed(move || {
            animated && visible.get() && b.media(|e| e.inline_frame_index(detail).is_some())
        });
        let rejected = signal(None::<String>);
        let native = computed(move || {
            if !animated || !visible.get() || !SYSTEM_VIDEO {
                return None;
            }
            b.watch(D::FILES | D::TIMELINE);
            b.media(|e| {
                let s = e.state();
                let m = s
                    .store
                    .messages
                    .iter()
                    .find(|m| m.id == id && !s.media_hidden(m))?;
                let (file, path) = m.media.as_ref()?.detail_file();
                let path = path?;
                (file == detail
                    && rejected.with(|bad| bad.as_deref() != Some(path))
                    && e.native_inline_video(detail) == Some(path))
                .then(|| path.to_owned())
            })
        });
        let poster = computed(move || {
            visible.get()
                && file > 0
                && b.media(|e| e.decoded_images().any(|(k, _)| k.0 == file && k.3.inline))
        });
        let fit = if sticker {
            nsh_core::ResizeMode::Contain
        } else {
            nsh_core::ResizeMode::Cover
        };
        container = container.child(when(
            move || poster.get() && !playing.get(),
            move || {
                untracked(|| media_viewer::inline_pixels(b, file)).map(|src| {
                    image(src)
                        .absolute()
                        .inset_0()
                        .w_full()
                        .h_full()
                        .object_fit(fit)
                        .test_id(&format!("thumbnail-{id}"))
                })
            },
        ));
        if animated {
            container = container.child(dynamic(move || {
                let path = native.get()?;
                Some(
                    view()
                        .absolute()
                        .inset_0()
                        .pointer_events(PointerEvents::None)
                        .child(
                            nsh_core::element::video(path.clone())
                                .test_id(&format!("inline-native-{id}"))
                                .w_full()
                                .h_full()
                                .muted(true)
                                .repeat(true)
                                .controls(false)
                                .on_error(move |_: &str| rejected.set(Some(path.clone()))),
                        ),
                )
            }));
            container = container.child(when(
                move || playing.get(),
                move || {
                    media_viewer::animated_pixels(b, Some(detail), fit)
                        .absolute()
                        .inset_0()
                        .test_id(&format!("thumbnail-{id}"))
                },
            ));
            if !sticker {
                container = container.child(badge("GIF".into()));
            }
        }
        if video {
            let player = use_context::<VideoPlayer>().unwrap();
            let state = computed(move || transfer(b, id, detail));
            if let Some((seconds, bytes)) = meta {
                let size = teleaf_core::attachments::display_size(bytes);
                container = container.child(badge(format!(
                    "{}:{:02} · {size}",
                    seconds / 60,
                    seconds % 60
                )));
            }
            return container
                .child(dynamic(move || {
                    let (path, busy, failed, queued, meta) = state.get()?;
                    let icon = if path.is_some() {
                        Icon::Play
                    } else if busy {
                        Icon::Close
                    } else {
                        Icon::Down
                    };
                    let label = if path.is_some() {
                        "播放"
                    } else if busy {
                        "取消下载"
                    } else if failed {
                        "重试"
                    } else {
                        "下载视频"
                    };
                    let mut control = view()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .label(label)
                        .test_id(&format!("video-control-{id}"))
                        .on_press(move || {
                            if let Some(path) = &path {
                                if SYSTEM_VIDEO {
                                    player.0.set(Some(Playback {
                                        id,
                                        file: detail,
                                        path: path.clone(),
                                        seconds: 0,
                                    }));
                                } else {
                                    select(b, id, Action::OpenExternal);
                                }
                            } else if busy {
                                b.dispatch(Cmd::CancelFileDownload(detail));
                            } else {
                                b.dispatch(Cmd::RequestFileDownload(detail));
                            }
                        })
                        .child(
                            view()
                                .w(px(48.))
                                .h(px(48.))
                                .rounded_full()
                                .bg(nsh_core::color::rgba(0x00000099))
                                .items_center()
                                .justify_center()
                                .child(icon_sized(icon, 22., AVATAR_INK)),
                        );
                    if queued {
                        control = control.child(badge("排队中".into()).top(px(40.)));
                    } else if let Some(meta) = meta.filter(|m| busy && m.size_bytes > 0) {
                        let ratio = meta.downloaded_bytes.min(meta.size_bytes) as f32
                            / meta.size_bytes as f32;
                        control = control.child(
                            view()
                                .absolute()
                                .bottom(px(0.))
                                .w_full()
                                .h(px(4.))
                                .bg(FIELD)
                                .test_id("download-progress")
                                .child(view().bg(BRAND).w(percentage(ratio)).h_full()),
                        );
                    }
                    Some(control)
                }))
                .into_element();
        }
        return container
            .on_press(move || b.dispatch(Cmd::OpenMediaPreview(id)))
            .child(when(
                move || !poster.get() && !playing.get() && native.with(Option::is_none),
                move || {
                    dynamic(move || {
                        let failed = b.read(D::FILES, |s| {
                            s.failed_files.contains(&file) || s.failed_files.contains(&detail)
                        });
                        note(if failed { "重试预览" } else { kind })
                    })
                },
            ))
            .into_element();
    }

    let file = media.detail_file().0;
    let kind = media.kind;
    let voice = use_context::<voice::Voice>();
    let transfer = computed(move || transfer(b, id, file));
    dynamic(move || {
        let (path, busy, failed, queued, meta) = transfer.get()?;
        let meta = meta.as_ref();
        if kind == MediaKind::Voice
            && let (Some(voice), Some(path)) = (voice, path.as_deref())
        {
            return Some(voice.card(b, id, file, path, meta.map_or(0, |m| m.duration_secs)));
        }
        if kind == MediaKind::Audio
            && let (Some(voice), Some(path)) = (voice, path.as_deref())
        {
            let title = meta
                .map(|m| m.title.as_str())
                .filter(|t| !t.is_empty())
                .or_else(|| meta.map(|m| m.file_name.as_str()).filter(|f| !f.is_empty()))
                .unwrap_or("音乐")
                .to_owned();
            let performer = meta.map(|m| m.performer.clone()).unwrap_or_default();
            return Some(voice.audio_card(
                b,
                id,
                file,
                path,
                (title, performer),
                meta.map_or(0, |m| m.duration_secs),
            ));
        }
        let (kind_label, kind_icon) = match kind {
            MediaKind::Voice => ("语音消息", Icon::Mic),
            MediaKind::Audio => ("音乐", Icon::Play),
            _ => ("文件", Icon::File),
        };

        let ready = path.is_some();
        let action_label = if ready {
            "打开"
        } else if busy {
            "取消下载"
        } else if failed {
            "重试"
        } else {
            "下载"
        };
        let name = meta
            .filter(|d| !d.file_name.is_empty())
            .map(|d| d.file_name.clone())
            .unwrap_or_else(|| kind_label.to_owned());
        let sub = if queued {
            "排队中".into()
        } else {
            meta.map(|d| {
                if kind == MediaKind::Voice && d.duration_secs > 0 {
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
            .unwrap_or_else(|| kind_label.to_owned())
        };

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
        if let Some(meta) = meta.filter(|d| busy && !queued && !ready && d.size_bytes > 0) {
            let progress =
                meta.downloaded_bytes.min(meta.size_bytes) as f32 / meta.size_bytes as f32;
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

        Some(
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
                .child(button(action_label, trigger)),
        )
    })
    .into_element()
}

pub(super) fn is_sticker(m: &Message, media: &MediaRef) -> bool {
    media.kind == MediaKind::Sticker
        || (media.kind == MediaKind::Animation && m.info.extras().set_id != 0)
}

fn badge(label: String) -> View {
    view()
        .absolute()
        .top(px(8.))
        .left(px(8.))
        .px_2()
        .py(px(2.))
        .rounded_md()
        .bg(nsh_core::color::rgba(0x00000099))
        .child(
            text(label)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(AVATAR_INK),
        )
}

pub(super) fn player(b: Bridge, player: VideoPlayer, playback: Playback) -> Dialog {
    let Playback {
        id, path, seconds, ..
    } = playback;
    let video_ref = element_ref();
    let close = move || player.0.set(None);
    let failed = signal(false);
    let external = move || {
        close();
        select(b, id, Action::OpenExternal);
    };
    nsh_base::dialog()
        .animation(ModalAnimation::None)
        .presentation(ModalPresentation::FullScreen)
        .close_on_escape(false)
        .on_cancel(close)
        .on_close(close)
        .child(
            view()
                .flex_1()
                .p_safe_area()
                .bg(rgb(0x101318))
                .test_id("video-player")
                .child(
                    window_bar(
                        52.,
                        view()
                            .gap_2()
                            .child(heading("视频").flex_1().truncate())
                            .child(button("系统播放器", external))
                            .child(button("关闭", close).test_id("close-video")),
                    )
                    .bg(PANEL)
                    .border_b_1()
                    .border_b_color(DIVIDER),
                )
                .child(
                    when(
                        move || !failed.get(),
                        move || {
                            nsh_core::element::video(path.clone())
                                .element_ref(&video_ref)
                                .on_load(move |_: &nsh_core::element::VideoInfo| {
                                    if seconds > 0 {
                                        video_ref.seek(f64::from(seconds));
                                    }
                                })
                                .flex_1()
                                .w_full()
                                .paused(false)
                                .controls(true)
                                .on_error(move |_: &str| failed.set(true))
                        },
                    )
                    .otherwise(move || {
                        view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .child(note("当前系统无法解码此视频").text_color(AVATAR_INK))
                            .child(button("用系统播放器打开", external))
                    }),
                ),
        )
}

type Transfer = (
    Option<String>,
    bool,
    bool,
    bool,
    Option<teleaf_core::store::MediaMeta>,
);

// File progress must never replace the poster or unrelated list cells.
fn transfer(b: Bridge, id: i64, file: i32) -> Option<Transfer> {
    b.read(D::FILES | D::TIMELINE, |s| {
        let m = s.store.messages.iter().find(|m| m.id == id)?;
        let (current, path) = m.media.as_ref()?.detail_file();
        if current != file {
            return None;
        }
        let meta = m.info.extras().media_meta.clone();
        let busy = s.large_file_pending(file) || meta.as_ref().is_some_and(|m| m.downloading);
        Some((
            path.map(str::to_owned),
            busy,
            s.failed_files.contains(&file),
            s.download_queued(file),
            meta,
        ))
    })
}
