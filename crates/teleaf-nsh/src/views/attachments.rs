use super::*;
use nsh_core::file_dialog::OpenDialog;
use teleaf_core::attachments::{display_size, parse_paths, photo_paths};

pub fn pick(b: Bridge, mode: Option<bool>) {
    let chat = b.read(D::default(), |s| s.store.active_chat);
    #[cfg(any(target_os = "ios", target_os = "android"))]
    if mode == Some(true) {
        // Pick one bounded, compatible image per request, not a gallery's
        // worth of full-resolution bytes. The staged file follows the same
        // lifetime and upload budget as a clipboard image.
        spawn(async move {
            let mut request = nsh_core::picker::PickRequest::default();
            request.max_dimension = Some(2560.into());
            let Some(file) = pick_images(request).await.pop() else {
                return;
            };
            let staged = blocking(move || crate::host::stage(file.data.bytes())).await;
            if !b.read(D::default(), |s| {
                s.store.active_chat == chat && !s.has_overlay()
            }) {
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
    spawn(async move {
        match pick_paths(OpenDialog::files().multiple(true)).await {
            Ok(Some(paths))
                if !paths.is_empty()
                    && b.read(D::default(), |s| {
                        s.store.active_chat == chat && (mode.is_some() || s.attachments.is_some())
                    }) =>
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
pub fn paste(b: Bridge, e: &nsh_core::PasteEvent) {
    if !e.uris.is_empty() {
        add_uris(b, &e.uris);
        return;
    }
    if !e.too_large.is_empty() || e.files.len() > 1 {
        b.error.set(Some(
            "请一次粘贴一张 32 MiB 以内的图片，或使用文件选择器".into(),
        ));
        return;
    }
    let Some(file) = e.files.first() else { return };
    let data = file.data.clone();
    let chat = b.read(D::default(), |s| s.store.active_chat);
    spawn(async move {
        let staged = blocking(move || crate::host::stage(&data)).await;
        if !b.read(D::default(), |s| {
            s.store.active_chat == chat && !s.has_overlay()
        }) {
            return;
        }
        match staged {
            Ok(Ok(image)) => {
                b.dispatch(Cmd::OpenAttachments { photos: true });
                b.dispatch(Cmd::AddAttachmentImage(image));
            }
            Ok(Err(error)) => b.error.set(Some(error)),
            Err(_) => b.error.set(Some("无法暂存图片".into())),
        }
    });
}
fn staged_thumb(b: Bridge, slot: usize, path: std::path::PathBuf) -> View {
    let is_img = photo_paths(std::slice::from_ref(&path));
    if !is_img {
        return view()
            .w(px(44.))
            .h(px(44.))
            .flex_none()
            .rounded_lg()
            .bg(ACTIVE)
            .items_center()
            .justify_center()
            .child(icon_sized(Icon::File, 20., ACCENT));
    }
    let key = (
        -(slot as i32 + 2000),
        96,
        96,
        teleaf_core::media::View {
            preview: true,
            ..Default::default()
        },
    );
    let src = b.tile_source(key, path.to_string_lossy().into_owned());
    view()
        .w(px(44.))
        .h(px(44.))
        .flex_none()
        .rounded_lg()
        .overflow_hidden()
        .bg(FIELD)
        .items_center()
        .justify_center()
        .child(dynamic(move || match src.get() {
            Some(pixels) => image(pixels)
                .w_full()
                .h_full()
                .object_fit(nsh_core::ResizeMode::Cover)
                .into_element(),
            None => icon_sized(Icon::File, 18., MUTED).into_element(),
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
    on_key("f7", move |_| b.dispatch(Cmd::PasteAttachment));
    view()
        .flex_1()
        .gap_2()
        .test_id("attachments")
        .on_file_drop(move |e: &FileDropEvent| dropped(b, e))
        .child(
            scroll().flex_1().child(
                view()
                    .gap_2()
                    .child(
                        row()
                            .flex_wrap()
                            .child(button("添加文件", move || pick(b, None)))
                            .child(button("从剪贴板粘贴", move || {
                                b.dispatch(Cmd::PasteAttachment)
                            })),
                    )
                    .child(when(
                        || !cfg!(any(target_os = "ios", target_os = "android")),
                        move || {
                            row()
                                .child(
                                    field("本地文件路径（支持拖拽文件到此窗口）")
                                        .flex_1()
                                        .test_id("path")
                                        .max_length(65536)
                                        .value(move || path.get())
                                        .on_change(move |v: &str| path.set(v.into()))
                                        .on_submit(move |_: &str| add()),
                                )
                                .child(button("加入", add))
                        },
                    ))
                    .child(dynamic(move || {
                        b.read(D::OVERLAY, |s| {
                            let p = s.attachments.as_ref()?;
                            let mut header = row()
                                .justify_between()
                                .child(note(format!("{} / 10 项", p.selected.len())));
                            if p.reply_to.is_some() {
                                header = header.child(note("回复当前消息").text_color(ACCENT));
                            }
                            let mut queue = view().gap_2().child(header);
                            for (i, item_path) in p.selected.iter().enumerate() {
                                let mut file = view().flex_1().min_w(px(0.)).child(
                                    text(
                                        item_path
                                            .file_name()
                                            .unwrap_or_default()
                                            .to_string_lossy()
                                            .into_owned(),
                                    )
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate(),
                                );
                                if let Some(f) = p.file_info.get(item_path) {
                                    file = file.child(note(format!(
                                        "{} {}",
                                        display_size(f.file_size),
                                        f.photo_summary.as_deref().unwrap_or_default()
                                    )));
                                }
                                queue = queue.child(
                                    row()
                                        .p_2()
                                        .rounded_xl()
                                        .bg(FIELD)
                                        .gap_3()
                                        .child(staged_thumb(b, i, item_path.clone()))
                                        .child(file)
                                        .child(
                                            button("移除", move || {
                                                b.dispatch(Cmd::RemoveAttachment(i))
                                            })
                                            .test_id(&format!("remove-{i}")),
                                        ),
                                );
                            }
                            if let Some(e) = &p.error {
                                queue = queue.child(note(e).text_color(DANGER));
                            }
                            let mut opts = row()
                                .flex_wrap()
                                .child(chip("照片压缩", p.photos, move || {
                                    b.action(Action::AttachmentPhotos)
                                }))
                                .child(chip("原文件", !p.photos, move || {
                                    b.action(Action::AttachmentFiles)
                                }));
                            if p.photos {
                                opts = opts.child(chip("剧透", p.spoiler, move || {
                                    b.action(Action::AttachmentSpoiler)
                                }));
                            }
                            Some(queue.child(opts))
                        })
                    }))
                    .child(
                        field("说明文字（⌘Enter 直接发送）")
                            .test_id("caption")
                            .auto_focus(true)
                            .multiline(true)
                            .h(px(84.))
                            .max_length(4096)
                            .value(move || {
                                b.read(D::OVERLAY, |s| {
                                    s.attachments
                                        .as_ref()
                                        .map(|p| p.caption.clone())
                                        .unwrap_or_default()
                                })
                            })
                            .on_change(move |v: &str| {
                                b.dispatch(Cmd::SetAttachmentCaption(v.into()))
                            }),
                    ),
            ),
        )
        .child(row().justify_end().child(cancel(b)).child(dynamic(move || {
            if busy.get() {
                note("正在压缩…").into_element()
            } else {
                btn_primary("发送附件", move || b.dispatch(Cmd::SubmitAttachments))
                    .test_id("send-queue")
                    .into_element()
            }
        })))
}
