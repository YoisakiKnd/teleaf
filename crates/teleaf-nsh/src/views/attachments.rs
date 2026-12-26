use super::*;
use nsh_core::file_dialog::OpenDialog;
use teleaf_core::attachments::{display_size, parse_paths, photo_paths};

pub fn pick(b: Bridge, mode: Option<bool>) {
    let target = destination(b);
    #[cfg(any(target_os = "ios", target_os = "android"))]
    if mode == Some(true) {
        // Pick one bounded, compatible image per request, not a gallery's
        // worth of full-resolution bytes. The staged file follows the same
        // lifetime and upload budget as a clipboard image.
        b.spawn(async move {
            let mut request = nsh_core::picker::PickRequest::default();
            request.max_dimension = Some(2560.into());
            let Some(file) = pick_images(request).await.pop() else {
                return;
            };
            let staged = blocking(move || crate::host::stage(file.data.bytes())).await;
            if destination(b) != target || b.read(D::default(), |s| s.has_overlay()) {
                return;
            }
            match staged {
                Ok(Ok(image)) => {
                    b.dispatch(Cmd::OpenAttachments { photos: true });
                    b.dispatch(Cmd::AddAttachmentImage(image));
                }
                Ok(Err(error)) => b.error.set(Some(error)),
                Err(_) => b.error.set(Some("无法暂存照片".into())),
            }
        });
        return;
    }
    b.spawn(async move {
        match pick_paths(OpenDialog::files().multiple(true)).await {
            Ok(Some(paths))
                if !paths.is_empty()
                    && destination(b) == target
                    && (mode.is_some() || target.2) =>
            {
                if let Some(photos) = mode {
                    b.dispatch(Cmd::OpenAttachments { photos });
                }
                b.dispatch(Cmd::AddAttachmentPaths(paths));
            }
            Err(e) => b.error.set(Some(e)),
            _ => {}
        }
    });
}
pub fn dropped(b: Bridge, e: &FileDropEvent) {
    add_uris(b, &e.uris);
}
fn add_uris(b: Bridge, uris: &[String]) {
    if uris.is_empty() {
        return;
    }
    let base = b.read(D::default(), |s| {
        s.attachments.as_ref().map(|p| p.directory.clone())
    });
    match parse_paths(
        &uris.join("\n"),
        base.as_deref().unwrap_or(std::path::Path::new(".")),
    ) {
        Ok(paths) => {
            if base.is_none() {
                b.dispatch(Cmd::OpenAttachments {
                    photos: photo_paths(&paths),
                });
            }
            b.dispatch(Cmd::AddAttachmentPaths(paths));
        }
        Err(e) => b.error.set(Some(e)),
    }
}
pub const PASTE_LIMIT: u64 = if cfg!(windows) { 64 << 20 } else { 32 << 20 };

fn destination(b: Bridge) -> (u64, u64, bool) {
    b.read(D::default(), |s| {
        (
            s.chat_generation,
            s.overlay_generation,
            s.attachments.is_some(),
        )
    })
}

pub fn paste(b: Bridge, e: &nsh_core::PasteEvent) {
    if !e.uris.is_empty() {
        add_uris(b, &e.uris);
        return;
    }
    if !e.too_large.is_empty() || e.files.len() > 1 {
        b.error
            .set(Some("请一次粘贴一张图片，过大的图片请作为文件发送".into()));
        return;
    }
    let Some(file) = e.files.first() else { return };
    // Bound native paste memory before copying an up-to-64 MiB bitmap. The
    // guard is owned by the job even if the field unmounts during encoding.
    static STAGING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    struct PasteGuard;
    impl Drop for PasteGuard {
        fn drop(&mut self) {
            STAGING.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    if STAGING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        b.error.set(Some("正在读取上一张图片，请稍后再粘贴".into()));
        return;
    }
    let guard = PasteGuard;
    let data = file.data.clone();
    let target = destination(b);
    b.spawn(async move {
        let staged = blocking(move || {
            let _guard = guard;
            crate::host::stage(&data)
        })
        .await;
        // Don't reopen a cancelled queue or add an old screenshot to a new chat.
        if destination(b) != target
            || !b.read(D::default(), |s| {
                s.store.active_chat.is_some() && (!s.has_overlay() || s.attachments.is_some())
            })
        {
            return;
        }
        match staged {
            Ok(Ok(image)) => {
                b.error.set(None);
                if !target.2 {
                    b.dispatch(Cmd::OpenAttachments { photos: true });
                }
                b.dispatch(Cmd::AddAttachmentImage(image));
            }
            Ok(Err(error)) => b.error.set(Some(error)),
            Err(_) => b.error.set(Some("无法暂存图片".into())),
        }
    });
}

fn picture(path: &std::path::Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "jpg" | "jpeg" | "jfif" | "png" | "webp" | "gif"
        )
    })
}

pub(super) fn height(b: Bridge) -> Points {
    b.read(D::OVERLAY, |s| {
        let Some(p) = &s.attachments else {
            return px(400.);
        };
        let content = match p.selected.as_slice() {
            [] => 168.,
            [path] if picture(path) => 316.,
            paths => 68. * paths.len().min(5) as f32,
        };
        px(content + 250. + if p.error.is_some() { 40. } else { 0. })
    })
}

pub(super) fn header(b: Bridge, close: impl Fn() + 'static) -> View {
    row()
        .flex_none()
        .child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                let p = s.attachments.as_ref()?;
                let title = if p.selected.is_empty() {
                    "添加附件"
                } else if !p.photos {
                    "发送文件"
                } else if p.selected.iter().all(|p| picture(p)) {
                    "发送图片"
                } else {
                    "发送媒体"
                };
                let mut label = row()
                    .flex_1()
                    .min_w(px(0.))
                    .child(heading(title).text_size(px(18.)));
                if p.reply_to.is_some() {
                    label = label.child(icon(Icon::Reply, ACCENT));
                }
                Some(
                    label.child(
                        note(format!("{} / 10 项", p.selected.len()))
                            .text_color(ACCENT)
                            .bg(ACTIVE)
                            .rounded_full()
                            .px_2()
                            .py_1(),
                    ),
                )
            })
        }))
        .child(icon_btn(Icon::Close, "关闭", close).test_id("dismiss"))
}

fn staged_thumb(b: Bridge, slot: usize, path: &std::path::Path, large: bool) -> View {
    let mut tile = view()
        .flex_none()
        .rounded_xl()
        .overflow_hidden()
        .bg(FIELD)
        .items_center()
        .justify_center();
    if large {
        tile = tile.w_full().h(px(244.));
    } else {
        tile = tile.w(px(48.)).h(px(48.));
    }
    if !picture(path) {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let glyph = match ext.as_str() {
            "mp4" | "mkv" | "mov" | "webm" => Icon::Play,
            "mp3" | "wav" | "flac" | "ogg" | "m4a" => Icon::Mic,
            _ => Icon::File,
        };
        return tile.bg(ACTIVE).child(icon_sized(glyph, 22., ACCENT));
    }
    let (w, h) = if large { (880, 488) } else { (96, 96) };
    let key = (
        b.read(D::default(), |s| {
            s.attachments
                .as_ref()
                .and_then(|p| p.file_info.get(path))
                .map_or_else(
                    || teleaf_core::attachments::preview_id(path),
                    |f| f.preview_id,
                )
        }),
        w,
        h,
        teleaf_core::media::View {
            preview: true,
            ..Default::default()
        },
    );
    let src = b.tile_source(key, path.to_string_lossy().into_owned());
    tile.child(dynamic(move || match src.get() {
        Some(pixels) => image(pixels)
            .w_full()
            .h_full()
            .object_fit(if large {
                nsh_core::ResizeMode::Contain
            } else {
                nsh_core::ResizeMode::Cover
            })
            .test_id(&format!("attachment-preview-{slot}"))
            .into_element(),
        None => icon_sized(Icon::File, 20., MUTED).into_element(),
    }))
}

fn selection(b: Bridge, paths: &[std::path::PathBuf]) -> View {
    if paths.is_empty() {
        return view()
            .w_full()
            .h(px(106.))
            .bg(ACTIVE)
            .rounded_xl()
            .items_center()
            .justify_center()
            .gap_2()
            .on_press(move || pick(b, None))
            .child(icon_sized(Icon::Attach, 26., ACCENT))
            .child(
                heading("选择文件或拖放到这里")
                    .text_size(px(15.))
                    .text_color(ACCENT),
            );
    }
    // Mode can change without changing the selection. Keep decoded thumbnails
    // mounted; only the per-photo delivery hint depends on the current mode.
    let photos = computed(move || {
        b.read(D::OVERLAY, |s| {
            s.attachments.as_ref().is_some_and(|p| p.photos)
        })
    });
    let mut list = view().gap_1();
    for (i, path) in paths.iter().enumerate() {
        let large = paths.len() == 1 && picture(path);
        let (name, (meta, delivery)) = b.read(D::default(), |s| {
            let p = s.attachments.as_ref();
            let clipboard = p.is_some_and(|p| {
                p.clipboard_images
                    .iter()
                    .any(|f| f.path.file_name() == path.file_name())
            });
            let name = if clipboard {
                "剪贴板图片".to_owned()
            } else {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            let meta = p
                .and_then(|p| p.file_info.get(path))
                .map(|info| {
                    if let Some((details, mode)) = info
                        .photo_summary
                        .as_deref()
                        .and_then(|s| s.split_once(" → "))
                    {
                        // GIF is sent as an animation, not converted to JPEG.
                        let still = picture(path)
                            && !path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"));
                        return (details.to_owned(), still.then(|| mode.to_owned()));
                    }
                    (display_size(info.file_size), None)
                })
                .unwrap_or_default();
            (name, meta)
        });
        let thumb = staged_thumb(b, i, path, large);
        let mut item = row().gap_3().py_2().min_w(px(0.));
        if large {
            list = list.child(thumb);
        } else {
            item = item.child(thumb);
        }
        list = list.child(
            item.child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_1()
                    .child(
                        text(name)
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate(),
                    )
                    .child(
                        row()
                            .gap_1()
                            .flex_wrap()
                            .child(note(meta))
                            .child(delivery.map(|mode| {
                                when(
                                    move || photos.get(),
                                    move || {
                                        note(mode.clone())
                                            .text_color(ACCENT)
                                            .bg(ACTIVE)
                                            .rounded_md()
                                            .px_1()
                                    },
                                )
                            })),
                    ),
            )
            .child(
                icon_btn(Icon::Trash, "移除", move || {
                    b.dispatch(Cmd::RemoveAttachment(i))
                })
                .test_id(&format!("remove-{i}")),
            ),
        );
    }
    list
}

fn options(b: Bridge) -> View {
    let mode = computed(move || {
        b.read(D::OVERLAY, |s| {
            s.attachments
                .as_ref()
                .map(|p| (p.photos, p.spoiler, p.preparing.is_some()))
        })
    });
    view().child(dynamic(move || {
        let (photos, spoiler, busy) = mode.get()?;
        let mut bar = row().flex_wrap().justify_between();
        let mut tabs = row().gap_1().p_1().bg(FIELD).rounded_xl();
        for (label, active, action) in [
            ("照片压缩", photos, Action::AttachmentPhotos),
            ("原文件", !photos, Action::AttachmentFiles),
        ] {
            tabs = tabs.child(
                button(label, move || b.action(action))
                    .disabled(busy)
                    .role(AccessibilityRole::Button)
                    .label(label)
                    .accessibility_state(move || nsh_core::AccessibilityState {
                        disabled: busy,
                        pressed: Some(if active {
                            nsh_core::Checked::True
                        } else {
                            nsh_core::Checked::False
                        }),
                        ..Default::default()
                    })
                    .bg(if active { ACTIVE } else { FIELD }),
            );
        }
        bar = bar.child(tabs);
        if photos {
            bar = bar.child(
                chip("剧透", spoiler, move || {
                    b.action(Action::AttachmentSpoiler)
                })
                .disabled(busy),
            );
        }
        Some(bar)
    }))
}

pub fn panel(b: Bridge) -> View {
    let path = signal(String::new());
    let add = move || {
        let parsed = b.read(D::default(), |s| {
            Some(parse_paths(
                &path.get_untracked(),
                &s.attachments.as_ref()?.directory,
            ))
        });
        match parsed {
            Some(Ok(paths)) => {
                b.dispatch(Cmd::AddAttachmentPaths(paths));
                path.set(String::new());
                b.error.set(None);
            }
            Some(Err(e)) => b.error.set(Some(e)),
            None => {}
        }
    };
    let busy = computed(move || {
        b.read(D::OVERLAY, |s| {
            s.attachments
                .as_ref()
                .is_some_and(|p| p.preparing.is_some())
        })
    });
    for key in ["mod+enter", "f8"] {
        on_key_with(
            key,
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                if !busy.get_untracked() {
                    b.dispatch(Cmd::SubmitAttachments);
                }
            },
        );
    }
    on_key("f7", move |_| {
        if !busy.get_untracked() {
            b.dispatch(Cmd::PasteAttachment)
        }
    });
    let paths = computed(move || {
        b.read(D::OVERLAY, |s| {
            s.attachments
                .as_ref()
                .map(|p| p.selected.clone())
                .unwrap_or_default()
        })
    });
    let show_path = signal(false);
    let drag_over = signal(false);
    view()
        .flex_1()
        .min_h(px(0.))
        .gap_2()
        .test_id("attachments")
        .on_file_drag_enter(move |_: &nsh_core::element::FileDragEvent| drag_over.set(true))
        .on_file_drag_leave(move || drag_over.set(false))
        .on_file_drop(move |e: &FileDropEvent| {
            drag_over.set(false);
            dropped(b, e)
        })
        .child(
            scroll().flex_1().min_h(px(0.)).child(
                view()
                    .gap_2()
                    .child(dynamic(move || selection(b, &paths.get())))
                    .child(when(
                        move || {
                            !cfg!(any(target_os = "ios", target_os = "android")) && show_path.get()
                        },
                        move || {
                            row()
                                .child(
                                    field("本地文件路径")
                                        .flex_1()
                                        .test_id("path")
                                        .max_length(65536)
                                        .value(move || path.get())
                                        .on_change(move |v: &str| path.set(v.into()))
                                        .on_submit(move |_: &str| add()),
                                )
                                .child(button("加入", add))
                        },
                    )),
            ),
        )
        .child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                s.attachments.as_ref()?.error.as_deref().map(|e| {
                    note(match e {
                        "GIF 请单独发送，音频请单独成组，或按 F5 使用原文件模式" => {
                            "GIF 请单独发送，音频请单独成组，或切换到“原文件”。"
                        }
                        _ => e,
                    })
                    .text_color(DANGER)
                })
            })
        }))
        .child(options(b))
        .child(
            field("添加说明…")
                .test_id("caption")
                .auto_focus(true)
                .multiline(true)
                .h(px(56.))
                .flex_none()
                .max_length(4096)
                .paste_max_size(PASTE_LIMIT)
                .on_paste(move |e: &nsh_core::PasteEvent| paste(b, e))
                .value(move || {
                    b.read(D::OVERLAY, |s| {
                        s.attachments
                            .as_ref()
                            .map(|p| p.caption.clone())
                            .unwrap_or_default()
                    })
                })
                .on_change(move |v: &str| b.dispatch(Cmd::SetAttachmentCaption(v.into()))),
        )
        .child(
            row()
                .flex_none()
                .gap_1()
                .child(
                    icon_btn(Icon::Plus, "添加文件", move || pick(b, None))
                        .test_id("add-file")
                        .disabled(move || busy.get()),
                )
                .child(
                    icon_btn(Icon::Copy, "从剪贴板粘贴", move || {
                        b.dispatch(Cmd::PasteAttachment)
                    })
                    .test_id("paste-attachment")
                    .disabled(move || busy.get()),
                )
                .child(when(
                    || !cfg!(any(target_os = "ios", target_os = "android")),
                    move || {
                        icon_btn_state(
                            Icon::Link,
                            "输入路径",
                            move || show_path.get(),
                            move || show_path.update(|v| *v = !*v),
                        )
                        .test_id("enter-path")
                    },
                ))
                .child(view().flex_1())
                .child(cancel(b).bg(PANEL))
                .child(dynamic(move || {
                    if busy.get() {
                        note("正在处理…").into_element()
                    } else {
                        let empty = paths.get().is_empty();
                        btn_primary("发送附件", move || b.dispatch(Cmd::SubmitAttachments))
                            .test_id("send-queue")
                            .disabled(empty)
                            .opacity(if empty { 0.5 } else { 1. })
                            .rounded_full()
                            .into_element()
                    }
                })),
        )
        .child(when(
            move || drag_over.get(),
            || {
                view()
                    .absolute()
                    .inset_0()
                    .rounded_xl()
                    .border_2()
                    .border_dashed()
                    .border_color(BRAND)
                    .bg(PANEL)
                    .opacity(0.92)
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None)
                    .child(heading("松开以添加到发送队列").text_color(ACCENT))
            },
        ))
}
