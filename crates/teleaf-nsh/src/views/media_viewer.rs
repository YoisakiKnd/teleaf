use super::*;
use nsh_core::{
    element::{ImageSrc, PanEvent},
    file_dialog::SaveDialog,
};
use std::path::PathBuf;
use teleaf_core::media::{ImageKey, View as Crop};

/// The engine lends pixels; NSH requires an owned 'static buffer. Transfer
/// only the displayed frame, never re-open an unbounded original in Image.
pub(super) fn inline_pixels(b: Bridge, file: i32) -> Option<ImageSrc> {
    b.media(|engine| {
        let (_, img) = engine
            .decoded_images()
            .find(|(key, _)| key.0 == file && key.3.inline)?;
        Some(ImageSrc::rgba(
            img.width(),
            img.height(),
            img.as_raw().clone(),
        ))
    })
}
/// Windows clears an image while a replacement source is loading. Keep
/// the last presented surface visible until the other surface reports Load.
pub(super) fn animated_pixels(b: Bridge, file: Option<i32>, fit: nsh_core::ResizeMode) -> View {
    let index = computed(move || {
        b.media(|e| match file {
            Some(id) => e.inline_frame_index(id),
            None => e.animation_frame_index(),
        })
    });
    let pixels = move || {
        untracked(|| {
            b.media(|e| {
                let (data, (w, h)) = e.shared_animation_frame(file)?;
                Some(ImageSrc::rgba(w, h, data))
            })
        })
    };
    let sources = [signal(ImageSrc::from("")), signal(ImageSrc::from(""))];
    let front = signal(0usize);
    let loading = signal(None::<usize>);
    let loaded = stored(None::<usize>);
    effect(move || {
        let Some(frame_idx) = index.get() else {
            return;
        };
        if loading.get().is_some() || loaded.get() == Some(frame_idx) {
            return;
        }
        if let Some(src) = pixels() {
            let next = 1 - front.get_untracked();
            loaded.replace(Some(frame_idx));
            loading.set(Some(next));
            sources[next].set(src);
        }
    });
    view().children(sources.into_iter().enumerate().map(move |(i, source)| {
        image(move || source.get())
            .absolute()
            .inset_0()
            .w_full()
            .h_full()
            .object_fit(fit)
            .opacity(move || if front.get() == i { 1.0_f32 } else { 0.0_f32 })
            .on_load(move |_: &Size<nsh_core::geometry::DevicePixels>| {
                if loading.get_untracked() == Some(i) {
                    loading.set(None);
                    front.set(i);
                }
            })
            .on_error(move |_: &str| {
                if loading.get_untracked() == Some(i) {
                    loading.set(None);
                }
            })
    }))
}

pub fn viewer(b: Bridge) -> Dialog {
    nsh_base::dialog()
        .animation(ModalAnimation::None)
        .presentation(ModalPresentation::FullScreen)
        .close_on_escape(false)
        .on_cancel(move || b.dispatch(Cmd::CloseMediaPreview))
        .on_close(move || b.dispatch(Cmd::CloseMediaPreview))
        .child(contents(b))
}

const WHITE: AdaptiveColor = AdaptiveColor::rgb(0xf5f8f7, 0xf5f8f7);
const DIM: AdaptiveColor = AdaptiveColor::rgb(0xb6c2c1, 0xb6c2c1);

fn control(id: &'static str, label: &'static str, click: impl Fn() + 'static) -> View {
    let side = px(if nsh_core::element::os().is_desktop() {
        36.
    } else {
        44.
    });
    view()
        .w(side)
        .h(side)
        .flex_none()
        .rounded_full()
        .items_center()
        .justify_center()
        .test_id(id)
        .label(label)
        .hover(|s| s.bg(nsh_core::color::rgba(0xffffff26)))
        .active(|s| s.bg(nsh_core::color::rgba(0xffffff40)))
        .tooltip(
            note(label)
                .text_color(WHITE)
                .bg(rgb(0x242c33))
                .rounded_md()
                .px_2()
                .py_1(),
        )
        .on_press(click)
}

// Use a handful of samples from the already decoded preview to tint the
// letterbox area. Never decode a second image or keep a second full frame.
fn backdrop(b: Bridge) -> View {
    let tint = signal(None::<ImageSrc>);
    let message = computed(move || b.read(D::OVERLAY, |s| s.preview_message));
    effect(move || {
        message.get();
        tint.set(None);
    });
    effect(move || {
        if tint.get().is_some() {
            return;
        }
        let Some(PreviewItem {
            file,
            animated: false,
            ..
        }) = current(b)
        else {
            return;
        };
        if let Some(src) = b.media(|engine| {
            let (_, img) = engine
                .decoded_images()
                .find(|(key, _)| key.0 == file && key.3.preview)?;
            if img.width() == 0 || img.height() == 0 {
                return None;
            }
            let mut colors = Vec::with_capacity(4 * 6 * 4);
            for y in 0..6 {
                for x in 0..4 {
                    let mut sum = [0u32; 3];
                    for dy in 0..4 {
                        for dx in 0..4 {
                            let p = img.get_pixel(
                                (x * 8 + dx * 2 + 1) * img.width() / 32,
                                (y * 8 + dy * 2 + 1) * img.height() / 48,
                            );
                            for c in 0..3 {
                                sum[c] += u32::from(p[c]) * u32::from(p[3]);
                            }
                        }
                    }
                    let strength = [4, 12, 20, 20, 12, 4][y as usize];
                    for c in 0..3 {
                        colors.push([10, 14, 19][c] + (sum[c] * strength / (16 * 255 * 100)) as u8);
                    }
                    colors.push(255);
                }
            }
            Some(ImageSrc::rgba(4, 6, colors))
        }) {
            tint.set(Some(src));
        }
    });
    view().absolute().size_full().child(dynamic(move || {
        tint.get().map(|src| {
            image(src)
                .size_full()
                .object_fit(nsh_core::ResizeMode::Stretch)
        })
    }))
}

type Position = Memo<(usize, usize)>;

fn header(b: Bridge, position: Position) -> impl IntoElement {
    window_bar(
        56.,
        view()
            .test_id("viewer-header")
            .child(dynamic(move || {
                b.read(D::OVERLAY | D::TIMELINE, |s| {
                    let id = s.preview_message?;
                    let m = s.preview_messages().iter().find(|m| m.id == id)?;
                    let author = s.store.sender_label(m);
                    let avatar_file = m
                        .sender
                        .and_then(|snd| s.store.sender_avatar(snd))
                        .map(|a| a.file_id);
                    let kind = match m.media.as_ref()?.kind {
                        teleaf_core::store::MediaKind::Sticker => "贴纸",
                        teleaf_core::store::MediaKind::Animation => "动图",
                        _ => "照片",
                    };
                    let subtitle = m
                        .info
                        .stamp
                        .map(|st| format!("{}  {}", st.date(), st.time()))
                        .unwrap_or_else(|| kind.into());
                    Some(
                        row()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_2()
                            .child(avatar::face(
                                b,
                                avatar::peer(m.sender),
                                &author,
                                avatar_file,
                                32.,
                            ))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(1.))
                                    .child(
                                        text(author)
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(WHITE)
                                            .truncate()
                                            .test_id("viewer-author"),
                                    )
                                    .child(
                                        text(subtitle)
                                            .text_size(px(11.5))
                                            .text_color(DIM)
                                            .truncate(),
                                    ),
                            ),
                    )
                })
            }))
            .child(dynamic(move || {
                let (index, count) = position.get();
                (count > 1).then(|| {
                    text(format!("{index} / {count}"))
                        .text_size(px(13.))
                        .text_color(DIM)
                        .mr_2()
                        .test_id("viewer-count")
                })
            }))
            .child(
                control("close-preview", "关闭预览", move || {
                    b.dispatch(Cmd::CloseMediaPreview)
                })
                .bg(nsh_core::color::rgba(0xffffff15))
                .child(icon_sized(Icon::Close, 20., WHITE)),
            ),
    )
}

fn arrow(b: Bridge, next: bool) -> View {
    let (id, label, glyph, action) = if next {
        (
            "preview-next",
            "下一张",
            Icon::ChevronRight,
            Action::PreviewNext,
        )
    } else {
        (
            "preview-prev",
            "上一张",
            Icon::ChevronLeft,
            Action::PreviewPrev,
        )
    };
    let button = control(id, label, move || b.action(action))
        .absolute()
        .top(percentage(0.5))
        .mt(px(if nsh_core::element::os().is_desktop() {
            -18.
        } else {
            -22.
        }))
        .bg(nsh_core::color::rgba(0x0b1219a0))
        .border_1()
        .border_color(nsh_core::color::rgba(0xffffff26))
        .hover(|s| s.bg(nsh_core::color::rgba(0x0b1219de)))
        .child(icon_sized(glyph, 20., WHITE));
    if next {
        button.right(px(12.))
    } else {
        button.left(px(12.))
    }
}

#[derive(Clone, Copy)]
struct Playback {
    native: Memo<Option<String>>,
    paused: Signal<bool>,
}

impl Playback {
    fn toggle(self, b: Bridge) {
        if self.native.with(Option::is_some) {
            self.paused.update(|paused| *paused = !*paused);
        } else {
            b.dispatch(Cmd::TogglePreviewAnimation);
        }
    }
}

fn toolbar(b: Bridge, saved: Signal<bool>, playback: Playback) -> View {
    let animated = computed(move || current(b).is_some_and(|item| item.animated));
    let zoom = computed(move || b.read(D::MEDIA_READY, |s| s.preview_view.zoom));
    row()
        .self_center()
        .flex_none()
        .gap(px(2.))
        .p_1()
        .rounded_full()
        .bg(nsh_core::color::rgba(0x232c32ed))
        .shadow_md()
        .border_1()
        .border_color(nsh_core::color::rgba(0xffffff24))
        .test_id("viewer-tools")
        .child(dynamic(move || {
            if animated.get() {
                let native = playback.native.with(Option::is_some);
                let playing = if native {
                    !playback.paused.get()
                } else {
                    b.media(|e| e.animation_playing())
                };
                return control(
                    "toggle-anim",
                    if playing { "暂停" } else { "播放" },
                    move || playback.toggle(b),
                )
                .disabled(move || !native && b.media(|e| e.animation_frame_index().is_none()))
                .disabled_style(|s| s.opacity(0.35))
                .child(icon_sized(
                    if playing { Icon::Pause } else { Icon::Play },
                    18.,
                    WHITE,
                ));
            }
            row()
                .gap(px(0.))
                .child(
                    control("zoom-out", "缩小", move || {
                        b.dispatch(Cmd::PreviewZoom(-1))
                    })
                    .disabled(move || zoom.get() <= 100)
                    .disabled_style(|s| s.opacity(0.35))
                    .child(icon_sized(Icon::Minus, 19., WHITE)),
                )
                .child(
                    control("reset-zoom", "重置缩放", move || {
                        b.action(Action::ZoomReset)
                    })
                    .w(px(56.))
                    .child(
                        text(move || format!("{}%", zoom.get()))
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(WHITE),
                    ),
                )
                .child(
                    control("zoom-in", "放大", move || b.dispatch(Cmd::PreviewZoom(1)))
                        .disabled(move || zoom.get() >= 400)
                        .disabled_style(|s| s.opacity(0.35))
                        .child(icon_sized(Icon::Plus, 19., WHITE)),
                )
        }))
        .child(
            view()
                .w(px(1.))
                .h(px(18.))
                .mx_1()
                .bg(nsh_core::color::rgba(0xffffff30)),
        )
        .child(
            control("open-external", "使用系统应用打开", move || {
                b.action(Action::OpenExternal)
            })
            .child(icon_sized(Icon::External, 18., WHITE)),
        )
        .child(
            control("save-preview", "另存为", move || save(b, Some(saved))).child(icon_sized(
                Icon::Download,
                20.,
                WHITE,
            )),
        )
}

fn contents(b: Bridge) -> View {
    let item = computed(move || current(b));
    let rejected = signal(None::<(i64, i32)>);
    let playback = Playback {
        paused: signal(false),
        native: computed(move || {
            let current = item.get()?;
            if !SYSTEM_VIDEO
                || !current.animated
                || rejected.get() == Some((current.id, current.file))
            {
                return None;
            }
            // The worker already verified a local MP4 signature. Don't
            // keep the previous page's video alive across edits or a re-cover.
            b.media(|e| {
                let (file, path) = e.native_animation_video()?;
                let s = e.state();
                let m = s
                    .preview_messages()
                    .iter()
                    .find(|m| m.id == current.id && !s.media_hidden(m))?;
                (s.window_focused
                    && current.file == file
                    && m.media.as_ref()?.detail_file() == (file, Some(path)))
                    .then(|| path.to_owned())
            })
        }),
    };
    let opts = || KeyOptions {
        when: nsh_core::keymap::When::Always,
        over_focused: nsh_core::keymap::OverFocused::Pointer,
        ..Default::default()
    };
    for key in ["left", "["] {
        on_key_with(key, opts(), move |_| b.action(Action::PreviewPrev));
    }
    for key in ["right", "]"] {
        on_key_with(key, opts(), move |_| b.action(Action::PreviewNext));
    }
    on_key_with("space", opts(), move |_| playback.toggle(b));
    on_key_with("0", opts(), move |_| b.action(Action::ZoomReset));
    for key in ["=", "plus", "shift+="] {
        on_key_with(key, opts(), move |_| b.dispatch(Cmd::PreviewZoom(1)));
    }
    on_key_with("-", opts(), move |_| b.dispatch(Cmd::PreviewZoom(-1)));
    on_key_with("o", opts(), move |_| b.action(Action::OpenExternal));
    let scale = stored(0f32);
    let zoom = move |delta: f32| {
        scale.with(|v| {
            if v.signum() != delta.signum() {
                *v = 0.;
            }
            *v += delta;
            if v.abs() >= 0.1 {
                b.dispatch(Cmd::PreviewZoom(if *v > 0. { 1 } else { -1 }));
                *v = 0.;
            }
        })
    };
    let target = computed(move || {
        b.read(D::MEDIA_READY | D::OVERLAY, |s| {
            s.preview_view.preview_frame()
        })
    });
    let has_animation = computed(move || b.media(|e| e.animation_frame_index().is_some()));
    let displayed = computed(move || display_frame(b, item.get().filter(|i| !i.animated)?));
    // NSH shares the displayed ImageSrc by reference. Only transfer new RGBA
    // bytes when the selected cache key changes, not on every wheel event.
    let still = computed(move || {
        let key = displayed.get()?;
        untracked(|| {
            b.media(|engine| {
                let img = engine.decoded_image(key)?;
                let src = ImageSrc::rgba(img.width(), img.height(), img.as_raw().clone());
                Some((src, key.3))
            })
        })
    });
    let saved = signal(false);
    let size = signal((0, 0));
    let original = stored(None);
    let pan_x = animated_value(0.0);
    let pan_y = animated_value(0.0);
    let pinch_scale = animated_value(1.0);
    let reset_gestures = move || {
        pan_x.set(0.0);
        pan_y.set(0.0);
        pinch_scale.set(1.0);
    };
    effect(move || {
        let pane = size.get();
        let Some(PreviewItem {
            file,
            id,
            thumbnail,
            animated: false,
            ..
        }) = item.get()
        else {
            return;
        };
        let Some(frame) = b
            .media(|engine| {
                engine
                    .decoded_images()
                    .filter(|(key, _)| key.0 == file && key.3.preview && key.3.zoom == 100)
                    .max_by_key(|(key, _)| key.1)
                    .map(|(_, image)| image.dimensions())
            })
            .or_else(|| {
                original
                    .get()
                    .filter(|(message, _)| *message == id)
                    .map(|(_, dims)| dims)
            })
            .or_else(|| {
                b.media(|engine| {
                    // A pinch may arrive before the full-size download completes.
                    engine
                        .decoded_images()
                        .find(|(key, _)| key.0 == thumbnail && key.3.inline)
                        .map(|(_, image)| image.dimensions())
                })
            })
        else {
            return;
        };
        original.replace(Some((id, frame)));
        let fit = Crop::fitted_axes(frame, pane);
        if b.read(D::default(), |s| s.preview_view.fit != fit) {
            b.dispatch(Cmd::SetPreviewFit(fit));
        }
    });
    on_key_with(
        "mod+s",
        KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        move |_| save(b, Some(saved)),
    );
    let message = computed(move || item.get().map(|i| i.id));
    effect(move || {
        message.get();
        target.get();
        reset_gestures();
    });
    effect(move || {
        message.get();
        scale.replace(0.);
        saved.set(false);
        playback.paused.set(false);
        rejected.set(None);
    });
    let position = computed(move || {
        b.read(D::OVERLAY | D::TIMELINE, |s| {
            let mut index = 0;
            let mut count = 0;
            for m in s.preview_messages() {
                if !s.media_hidden(m)
                    && m.media
                        .as_ref()
                        .is_some_and(|media| media.kind.is_inline_image())
                {
                    count += 1;
                    if Some(m.id) == s.preview_message {
                        index = count;
                    }
                }
            }
            (index, count)
        })
    });
    view()
        .flex_1()
        .text_color(WHITE)
        .bg(rgb(0x0b0f14))
        .test_id("viewer")
        .p_safe_area()
        .child(backdrop(b))
        .child(header(b, position))
        .child(dynamic(move || {
            b.error
                .get()
                .or_else(|| {
                    b.read(D::NOTICE, |s| {
                        s.notice.as_ref().filter(|_| s.notice_error).cloned()
                    })
                })
                .map(|message| {
                    note(message)
                        .px_4()
                        .text_color(DANGER)
                        .on_press(move || b.error.set(None))
                })
        }))
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .overflow_hidden()
                .test_id("viewer-stage")
                .on_layout(move |bounds: &Bounds<Points>| {
                    size.set((bounds.size.width.0 as u32, bounds.size.height.0 as u32));
                })
                .on_wheel(move |e: &nsh_core::WheelEvent| zoom(-e.delta.points(px(32.)).y.0 / 240.))
                .on_pinch(move |e: &nsh_core::PinchEvent| zoom(e.delta.0))
                .pinch_value(&pinch_scale)
                .on_pinch_end(move |_: &nsh_core::element::GestureEvent| pinch_scale.set(1.0))
                .pan_enabled(true)
                .pan_values(Some(&pan_x), Some(&pan_y))
                .on_pan_end(move |event: &PanEvent| {
                    pan_x.set(0.0);
                    pan_y.set(0.0);
                    if event.cancelled {
                        return;
                    }
                    let (dx, dy) = (event.translation.x.0, event.translation.y.0);
                    let viewport = size.get();
                    if target.get().zoom > 100 {
                        b.dispatch(Cmd::PreviewPan {
                            movement: (dx as i32, dy as i32),
                            viewport,
                        });
                    } else if dx.abs() >= (viewport.0 as f32 * 0.16).clamp(48., 96.)
                        && dx.abs() > dy.abs() * 1.5
                    {
                        b.action(if dx < 0. {
                            Action::PreviewNext
                        } else {
                            Action::PreviewPrev
                        });
                    }
                })
                .child(dynamic(move || {
                    let PreviewItem {
                        failed,
                        id,
                        animated,
                        file,
                        thumbnail,
                    } = item.get()?;
                    let requested = target.get();
                    if animated && let Some(path) = playback.native.get() {
                        return Some(
                            view()
                                .flex_1()
                                .w_full()
                                .on_press(move || playback.toggle(b))
                                .child(
                                    nsh_core::element::video(path)
                                        .test_id("native-animation")
                                        .flex_1()
                                        .w_full()
                                        .muted(true)
                                        .repeat(true)
                                        .controls(false)
                                        .paused(move || playback.paused.get())
                                        .on_error(move |_: &str| rejected.set(Some((id, file)))),
                                )
                                .into_element(),
                        );
                    }
                    if animated && has_animation.get() {
                        return Some(
                            view()
                                .flex_1()
                                .w_full()
                                .on_press(move || b.dispatch(Cmd::TogglePreviewAnimation))
                                .child(
                                    animated_pixels(b, None, nsh_core::ResizeMode::Contain)
                                        .flex_1()
                                        .w_full()
                                        .test_id("preview-pixels"),
                                )
                                .into_element(),
                        );
                    }
                    if animated
                        && (rejected.get() == Some((id, file)) || b.media(|e| e.animation_failed()))
                    {
                        if let Some(src) = inline_pixels(b, thumbnail) {
                            return Some(
                                image(src)
                                    .test_id("animation-poster")
                                    .flex_1()
                                    .w_full()
                                    .object_fit(nsh_core::ResizeMode::Contain)
                                    .into_element(),
                            );
                        }
                        return Some(
                            view()
                                .flex_1()
                                .items_center()
                                .justify_center()
                                .child(note("当前无法播放此动图").text_color(DIM))
                                .into_element(),
                        );
                    }
                    let frame = if animated || failed {
                        None
                    } else {
                        still.get()
                    };
                    if let Some((src, shown)) = frame {
                        let pending = shown != requested;
                        return Some(
                            view()
                                .test_id(if pending {
                                    "preview-pending"
                                } else if (shown.x, shown.y) == (500, 500) {
                                    "centered"
                                } else {
                                    "panned"
                                })
                                .flex_1()
                                .w_full()
                                .on_press(move |e: &PressEvent| {
                                    if e.clicks == 2 {
                                        if requested.zoom > 100 {
                                            b.action(Action::ZoomReset)
                                        } else {
                                            b.dispatch(Cmd::PreviewZoom(2))
                                        }
                                    }
                                })
                                .child(
                                    image(src)
                                        .test_id(if pending {
                                            "preview-placeholder"
                                        } else {
                                            "preview-pixels"
                                        })
                                        .flex_1()
                                        .w_full()
                                        .object_fit(nsh_core::ResizeMode::Contain)
                                        .bind_translate_x(&pan_x)
                                        .bind_translate_y(&pan_y)
                                        .bind_scale(&pinch_scale),
                                )
                                .into_element(),
                        );
                    }
                    Some(
                        view()
                            .flex_1()
                            .justify_center()
                            .items_center()
                            .child(if failed {
                                row()
                                    .rounded_full()
                                    .bg(rgb(0x28343d))
                                    .px_4()
                                    .py_2()
                                    .child(icon_sized(Icon::Repeat, 16., WHITE))
                                    .child(text("重试下载").text_color(WHITE).text_size(px(13.)))
                                    .on_press(move || b.dispatch(Cmd::OpenMediaPreview(id)))
                            } else {
                                view().child(note("载入中…").text_color(DIM))
                            })
                            .into_element(),
                    )
                }))
                .child(when(move || position.get().0 > 1, move || arrow(b, false)))
                .child(when(
                    move || {
                        let (i, n) = position.get();
                        i > 0 && i < n
                    },
                    move || arrow(b, true),
                )),
        )
        .child(dynamic(move || {
            b.read(D::OVERLAY | D::TIMELINE, |s| {
                let id = s.preview_message?;
                let m = s.preview_messages().iter().find(|m| m.id == id)?;
                let (caption, start) = timeline::clean_body(m)?;
                let caption = if s.revealed_spoilers.contains(&id) {
                    caption.to_owned()
                } else {
                    m.snippet(start, usize::MAX)
                };
                Some(
                    scroll()
                        .max_h(px(68.))
                        .max_w(px(640.))
                        .self_center()
                        .test_id("viewer-caption")
                        .child(
                            text(caption)
                                .px_4()
                                .py_2()
                                .text_size(px(14.))
                                .text_color(WHITE),
                        ),
                )
            })
        }))
        .child(dynamic(move || {
            if saved.get() {
                return Some(note("保存成功").self_center().text_color(BRAND));
            }
            let current = item.get()?;
            current.animated.then(|| {
                let hint = if playback.native.with(Option::is_some) {
                    if playback.paused.get() {
                        "Space 继续"
                    } else {
                        "Space 暂停"
                    }
                } else if rejected.get() == Some((current.id, current.file)) {
                    "系统播放器无法解码此动图"
                } else {
                    b.media(|e| e.animation_hint())
                };
                // The toolbar is also available without a physical keyboard.
                // Keep decode errors visible, but don't suggest desktop keys on touch.
                let hint = if nsh_core::element::os().is_desktop() {
                    hint
                } else {
                    match hint {
                        "Space 暂停" => "播放中",
                        "Space 继续" => "已暂停",
                        _ => hint.strip_suffix(" · o 用系统程序打开").unwrap_or(hint),
                    }
                };
                note(hint).self_center().text_color(DIM)
            })
        }))
        .child(toolbar(b, saved, playback).mt_2().mb_4())
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewItem {
    id: i64,
    file: i32,
    thumbnail: i32,
    failed: bool,
    animated: bool,
}

fn current(b: Bridge) -> Option<PreviewItem> {
    b.read(D::OVERLAY | D::MEDIA_READY | D::TIMELINE, |s| {
        let id = s.preview_message?;
        let media = s
            .preview_messages()
            .iter()
            .find(|m| m.id == id && !s.media_hidden(m))?
            .media
            .as_ref()?;
        let file = media.detail_file().0;
        Some(PreviewItem {
            id,
            file,
            thumbnail: media.file_id,
            failed: s.failed_files.contains(&file),
            animated: media.kind == teleaf_core::store::MediaKind::Animation,
        })
    })
}

// While the decoder works, prefer the last
// crop of this file, then its timeline thumbnail. Never borrow another page.
fn display_frame(b: Bridge, item: PreviewItem) -> Option<ImageKey> {
    b.media(|engine| {
        let target = engine.state().preview_view.preview_frame();
        engine
            .decoded_images()
            .map(|(key, _)| key)
            .filter(|key| {
                (key.3.preview && key.0 == item.file) || (key.3.inline && key.0 == item.thumbnail)
            })
            .max_by_key(|key| (key.3 == target, key.3.preview, key.1))
    })
}
pub fn save_selected(b: Bridge) {
    b.dispatch(Cmd::CloseOverlays);
    save(b, None);
}
fn save(b: Bridge, saved: Option<Signal<bool>>) {
    if !b.read(D::default(), |s| {
        s.can_export_media(s.preview_message.or(s.selected_message))
    }) {
        b.error.set(Some("该媒体受保护或尚未揭示".into()));
        return;
    }
    if cfg!(any(target_os = "ios", target_os = "android")) {
        b.action(Action::OpenExternal);
        return;
    }
    if let Some(saved) = saved {
        saved.set(false);
    }
    let Some((chat, id, file, source)) = b.read(D::default(), |s| {
        let id = s.preview_message.or(s.selected_message)?;
        let media = s
            .preview_messages()
            .iter()
            .find(|m| m.id == id)?
            .media
            .as_ref()?;
        let (file, path) = media.detail_file();
        Some((s.store.active_chat?, id, file, PathBuf::from(path?)))
    }) else {
        b.error.set(Some("请等待文件下载完成".into()));
        return;
    };
    let directory = b.read(D::default(), |s| s.download_dir.clone());
    b.spawn(async move {
        let name = source.file_name().unwrap_or_default().to_string_lossy();
        let mut dialog = SaveDialog::new().file_name(name);
        if let Some(path) = directory {
            dialog = dialog.directory(path);
        }
        match pick_save_path(dialog).await {
            Ok(Some(path)) => {
                // The dialog can outlive the chat, the media, or its permission.
                if !b.read(D::default(), |s| {
                    s.store.active_chat == Some(chat)
                        && s.can_export_media(Some(id))
                        && s.preview_messages()
                            .iter()
                            .find(|m| m.id == id)
                            .and_then(|m| m.media.as_ref())
                            .is_some_and(|media| media.detail_file() == (file, source.to_str()))
                }) {
                    b.error.set(Some("媒体或保存权限已变化，已取消保存".into()));
                    return;
                }
                let result = blocking(move || {
                    let mut input = std::fs::File::open(source)?;
                    let mut output = std::fs::File::create_new(&path)?;
                    if let Err(error) = std::io::copy(&mut input, &mut output) {
                        drop(output);
                        let _ = std::fs::remove_file(path);
                        return Err(error);
                    }
                    Ok::<_, std::io::Error>(())
                })
                .await;
                if matches!(result, Ok(Ok(_))) {
                    if let Some(saved) = saved {
                        saved.set(true);
                    }
                } else {
                    b.error.set(Some("保存失败，请选择可写的新文件名".into()));
                }
            }
            Err(e) => b.error.set(Some(e)),
            Ok(None) => {}
        }
    });
}
