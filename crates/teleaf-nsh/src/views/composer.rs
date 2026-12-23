use super::*;
use teleaf_core::InputMode;

pub(super) const MAX_WIDTH: f32 = 760.;

pub fn composer(b: Bridge, picker: picker::Picker) -> View {
    let desktop = use_context::<DesktopWindow>().is_some();
    let compact = !desktop && window().width.0 < COMPACT;
    let height = signal(38f32);
    let input = picker.input;
    let mode = computed(move || b.read(D::COMPOSER, |s| s.input_mode));
    let silent = computed(move || b.read(D::COMPOSER, |s| s.silent_send));
    let context = dynamic(move || {
        let (id, label, glyph, cancel) = match mode.get() {
            InputMode::Reply(id) => (id, "回复", Icon::Reply, InputMode::Send),
            InputMode::Edit(id) => (id, "编辑消息", Icon::Edit, InputMode::Off),
            _ => return None,
        };
        let (who, snippet, quoted) = b.read(D::TIMELINE | D::COMPOSER, |s| {
            let quote = matches!(mode.get_untracked(), InputMode::Reply(_))
                .then(|| s.reply_quote.clone())
                .flatten();
            let (who, body) = s
                .active_messages()
                .iter()
                .find(|m| m.id == id)
                .map(|m| {
                    let clean = timeline::clean_body(m)
                        .map(|(t, _)| t)
                        .unwrap_or(m.text.as_str());
                    (
                        s.store.sender_label(m),
                        clean.chars().take(80).collect::<String>(),
                    )
                })
                .unwrap_or_default();
            match quote {
                Some(q) if !q.is_empty() => (who, q.chars().take(80).collect(), true),
                _ => (who, body, false),
            }
        });
        let header = match (who.is_empty(), quoted) {
            (true, true) => format!("{label} · 引用片段"),
            (true, false) => label.to_owned(),
            (false, true) => format!("{label} {who} · 引用片段"),
            (false, false) => format!("{label} {who}"),
        };
        Some(
            row()
                .test_id("context")
                .px_1()
                .child(icon_sized(glyph, 16., ACCENT))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .border_l(px(3.))
                        .border_l_color(BRAND)
                        .pl_2()
                        .child(
                            text(header)
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ACCENT)
                                .truncate(),
                        )
                        .child(note(snippet).truncate()),
                )
                .child(button("取消", move || {
                    b.dispatch(Cmd::SetInputMode(cancel))
                })),
        )
    });
    let attach = element_ref();
    let files = signal(false);
    let focused = signal(false);
    let selected = signal(0usize);
    let marked = use_context::<Ime>().unwrap().0;
    let suggestions =
        computed(move || b.read(D::COMPOSER | D::OVERLAY | D::CHAT_INFO, |s| s.suggestions()));
    let count = computed(move || suggestions.with(Vec::len));
    let can_up_edit = computed(move || {
        b.read(D::COMPOSER, |s| {
            s.draft.is_empty() && matches!(s.input_mode, InputMode::Off | InputMode::Send)
        })
    });
    effect(move || {
        let n = count.get();
        let up_edit = can_up_edit.get();
        if !focused.get() || marked.get() {
            return;
        }
        let options = || KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        };
        on_key("f7", move |_| b.action(Action::PasteClipboard));
        if n > 0 {
            for (key, step) in [("up", -1isize), ("down", 1)] {
                on_key_with(key, options(), move |_| {
                    selected.update(|i| *i = i.saturating_add_signed(step).min(n - 1))
                });
            }
            on_key_with("tab", options(), move |_| {
                b.action(Action::Complete(selected.get_untracked()))
            });
        } else if up_edit {
            on_key_with("up", options(), move |_| {
                b.dispatch(Cmd::EditLastOutgoing);
            });
        }
    });
    let editor = bare_field("输入消息…")
        .test_id("composer")
        .element_ref(&input)
        .multiline(true)
        .max_length(65536)
        .on_focus(move || focused.set(true))
        .on_blur(move || {
            focused.set(false);
            marked.set(false)
        })
        .paste_max_size(32u64 << 20)
        .on_paste(move |e: &nsh_core::PasteEvent| attachments::paste(b, e))
        .submit_behavior(if cfg!(any(target_os = "ios", target_os = "android")) {
            SubmitBehavior::Newline
        } else {
            SubmitBehavior::Submit
        })
        .h(move || {
            // Scroll long drafts inside the native input in a short tile.
            // Keep the measured height so growing the window restores it.
            let cap = if desktop {
                (window().height.0 - 360.).clamp(56., 136.)
            } else {
                136.
            };
            px(height.get().min(cap))
        })
        .flex_1()
        .on_content_size_change(move |size: &Size<Points>| {
            height.set((size.height.0 + 12.).clamp(38., 136.))
        })
        .value(move || b.read(D::COMPOSER, |s| s.draft.clone()))
        .on_change(move |value: &str| {
            selected.set(0);
            b.dispatch(Cmd::SetDraft(value.into()))
        })
        .on_submit(move |_: &str| {
            if count.get_untracked() > 0 {
                b.action(Action::Complete(selected.get_untracked()))
            } else {
                b.dispatch(Cmd::SendText)
            }
        });
    view()
        .bg(PANEL)
        .on_layout(move |rect: &Bounds<Points>| picker.composer_height.set(rect.size.height.0))
        .border_t_1()
        .border_t_color(DIVIDER)
        .px(px(if compact { 6. } else { 12. }))
        .py_2()
        .child(
            view()
                .w_full()
                .max_w(px(MAX_WIDTH))
                .self_center()
                .gap_2()
                .child(context)
                .child(extras(b, selected, suggestions))
                .child(
                    row()
                        .items_end()
                        .gap_1()
                        .child(
                            icon_btn_state(
                                Icon::Attach,
                                "发送照片或文件",
                                move || files.get(),
                                move || {
                                    picker.close();
                                    files.set(!files.get_untracked());
                                },
                            )
                            .mb(px(if compact { 0. } else { 3. }))
                            .element_ref(&attach)
                            .test_id("attach"),
                        )
                        .child(
                            row()
                                .flex_1()
                                .min_w(px(0.))
                                .items_end()
                                .bg(if compact { FIELD } else { PANEL })
                                .rounded(px(22.))
                                .pr_1()
                                .gap_1()
                                .child(editor.min_w(px(0.)).mb(px(if compact { 3. } else { 0. })))
                                .child(picker.trigger().mb(px(if compact { 0. } else { 3. }))),
                        )
                        .child(dynamic(move || {
                            let silent = silent.get();
                            let side = px(if compact { 44. } else { 38. });
                            let kind = if matches!(mode.get(), InputMode::Edit(_)) {
                                Icon::Check
                            } else if silent {
                                Icon::Mute
                            } else {
                                Icon::Send
                            };
                            view()
                                .w(side)
                                .h(side)
                                .flex_none()
                                .rounded_full()
                                .bg(BRAND)
                                .hover(|s| s.opacity(0.88))
                                .active(|s| s.opacity(0.72))
                                .items_center()
                                .justify_center()
                                .test_id("send")
                                .tooltip(
                                    note(if matches!(mode.get(), InputMode::Edit(_)) {
                                        "保存修改"
                                    } else if silent {
                                        "静音发送（右键或长按取消静音）"
                                    } else {
                                        "发送（右键或长按切换静音发送）"
                                    })
                                    .bg(PANEL)
                                    .border_1()
                                    .border_color(DIVIDER)
                                    .rounded_md()
                                    .px_2()
                                    .py_1(),
                                )
                                .on_press(move || b.dispatch(Cmd::SendText))
                                .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| {
                                    b.action(Action::Silent)
                                })
                                .on_long_press(move || b.action(Action::Silent))
                                .child(icon_sized(kind, 21., ON_BRAND))
                        })),
                ),
        )
        .child(
            nsh_base::popover()
                .anchor(attach)
                .placement(Placement::Top)
                .open(move || Some(files.get()))
                .on_open_change(move |e: &nsh_base::PopoverEvent| {
                    if let nsh_base::PopoverEvent::OpenChange(v, _) = e {
                        files.set(*v)
                    }
                })
                .child(
                    view()
                        .bg(PANEL)
                        .border_1()
                        .border_color(DIVIDER)
                        .p_1()
                        .gap(px(2.))
                        .rounded_xl()
                        .shadow_md()
                        .min_w(px(164.))
                        .child(button("照片", move || {
                            files.set(false);
                            attachments::pick(b, Some(true))
                        }))
                        .child(button("附件", move || {
                            files.set(false);
                            attachments::pick(b, Some(false))
                        }))
                        .child(button("粘贴剪贴板", move || {
                            files.set(false);
                            b.action(Action::PasteClipboard);
                        }))
                        .child(
                            button("附件队列", move || {
                                files.set(false);
                                b.dispatch(Cmd::OpenAttachments { photos: false })
                            })
                            .test_id("queue"),
                        ),
                ),
        )
}

fn extras(
    b: Bridge,
    selected: Signal<usize>,
    suggestions: Memo<Vec<(String, String)>>,
) -> AnyElement {
    dynamic(move || {
        let completions = suggestions.get();
        b.read(D::CHAT_INFO | D::OVERLAY, |s| {
            if !completions.is_empty() {
                return Some(
                    view()
                        .absolute()
                        .bottom(px(58.))
                        .left(px(8.))
                        .right(px(8.))
                        .bg(PANEL)
                        .border_1()
                        .border_color(DIVIDER)
                        .shadow_md()
                        .rounded_xl()
                        .p_1()
                        .children(
                            completions
                                .into_iter()
                                .enumerate()
                                .map(|(i, (token, label))| {
                                    action(b, &format!("{token} {label}"), Action::Complete(i))
                                        .bg(
                                            move || {
                                                if i == selected.get() { ACTIVE } else { PANEL }
                                            },
                                        )
                                        .test_id(&format!("complete-{i}"))
                                }),
                        )
                        .into_element(),
                );
            }
            let k = s.keyboard().filter(|k| !k.rows.is_empty())?;
            let mut panel = view().gap_1().child(action(
                b,
                if k.hidden {
                    "展开键盘"
                } else {
                    "收起键盘"
                },
                Action::BotToggle,
            ));
            if !k.hidden {
                let mut index = 0;
                panel = panel.child(scroll().max_h(px(128.)).child(view().gap_1().children(
                    k.rows.iter().map(|keys| {
                        row().gap_1().children(keys.iter().map(|label| {
                            let i = index;
                            index += 1;
                            action(b, label, Action::BotSend(i)).flex_1()
                        }))
                    }),
                )));
            }
            Some(panel.into_element())
        })
    })
    .into_element()
}
