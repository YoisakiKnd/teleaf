use super::*;
use teleaf_core::InputMode;

pub(super) const MAX_WIDTH: f32 = 760.;

fn failure_row(
    b: Bridge,
    i: usize,
    item: teleaf_core::sync::FailedSubmission,
    confirm: Signal<Option<usize>>,
) -> View {
    let id = item.id;
    view()
        .bg(FIELD)
        .p_2()
        .rounded_lg()
        .gap_1()
        // Only the core's privacy-safe summary belongs here, never the draft.
        .child(
            row()
                .child(
                    note((i + 1).to_string())
                        .text_color(DANGER)
                        .bg(PANEL)
                        .rounded_full()
                        .px_2()
                        .py_1(),
                )
                .child(
                    text(item.label)
                        .text_color(INK)
                        .text_size(px(13.))
                        .flex_1()
                        .min_w(px(0.)),
                ),
        )
        .child(dynamic(move || {
            let mut actions = row().gap_1().flex_wrap();
            if confirm.get() == Some(id) {
                actions = actions
                    .child(
                        btn_danger("确认丢弃", move || {
                            confirm.set(None);
                            b.action(Action::DiscardFailed(id));
                        })
                        .test_id("outbox-confirm"),
                    )
                    .child(button("取消", move || confirm.set(None)));
            } else {
                actions = actions.child(
                    button(
                        if item.here {
                            "恢复编辑"
                        } else {
                            "前往会话"
                        },
                        move || {
                            confirm.set(None);
                            b.action(Action::ReviewFailed(id));
                        },
                    )
                    .test_id(&format!("outbox-review-{i}")),
                );
                if item.can_copy {
                    actions = actions.child(button("复制文字", move || {
                        b.action(Action::CopyFailed(id))
                    }));
                }
                actions = actions.child(
                    btn_danger("丢弃", move || confirm.set(Some(id)))
                        .test_id(&format!("outbox-discard-{i}")),
                );
            }
            actions
        }))
}

fn failure_manager(b: Bridge) -> AnyElement {
    let expanded = signal(false);
    let confirm = signal(None::<usize>);
    let failures = computed(move || {
        b.read(D::COMPOSER | D::ACTIVE_CHAT | D::CHAT_LIST, |s| {
            s.failed_submissions().collect::<Vec<_>>()
        })
    });
    dynamic(move || {
        let items = failures.get();
        if items.is_empty() {
            return None;
        }
        let count = items.len();
        let show = expanded.get();
        let header = button(
            if show {
                "收起失败记录".into()
            } else {
                format!("发送失败 · {count}")
            },
            move || {
                confirm.set(None);
                expanded.set(!show);
            },
        )
        .test_id("outbox-toggle")
        .self_start();
        let pane = view().gap_1().child(header);
        if !show {
            return Some(pane);
        }
        Some(
            pane.child(
                scroll().max_h(px(176.)).test_id("outbox-list").child(
                    view().gap_2().children(
                        items
                            .into_iter()
                            .enumerate()
                            .map(move |(i, item)| failure_row(b, i, item, confirm)),
                    ),
                ),
            ),
        )
    })
    .into_element()
}

pub fn composer(b: Bridge, picker: picker::Picker) -> View {
    let desktop = use_context::<DesktopWindow>().is_some();
    let compact = move || touch_compact(desktop);
    let height = signal(38f32);
    let input = picker.input;
    let formatting = signal(false);
    let selection = stored(None::<(u32, u32)>);
    let format = move |style: Format| {
        let draft = b.read(D::default(), |s| s.draft.clone());
        let Some((draft, start, end)) = style.apply(&draft, selection.get()) else {
            b.error.set(Some("选区无效或消息过长".into()));
            return;
        };
        b.dispatch(Cmd::SetDraft(draft));
        input.focus();
        input.set_selection(start, end);
        selection.replace(Some((start, end)));
        formatting.set(true);
    };
    let mode = computed(move || b.read(D::COMPOSER, |s| s.input_mode));
    effect(move || {
        if matches!(mode.get(), InputMode::Reply(_) | InputMode::Edit(_)) {
            input.focus();
        }
    });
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
                    let base = timeline::clean_body(m).map_or(0, |(_, base)| base);
                    (s.store.sender_label(m), m.snippet(base, 80))
                })
                .unwrap_or_default();
            match quote {
                Some(q) if !q.is_empty() => (who, q.chars().take(80).collect(), true),
                _ if body.is_empty() => (who, format!("消息 #{id}"), false),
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
                .child(
                    icon_btn(Icon::Close, "取消", move || {
                        b.dispatch(Cmd::SetInputMode(cancel))
                    })
                    .label("取消")
                    .test_id("cancel-context"),
                ),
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
    effect(move || {
        let n = count.get();
        selected.update(|i| {
            let clamped = if n == 0 { 0 } else { (*i).min(n - 1) };
            if *i != clamped {
                *i = clamped;
            }
        });
    });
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
        for (shortcut, style) in [
            ("mod+shift+b", Format::Bold),
            ("mod+i", Format::Italic),
            ("mod+u", Format::Underline),
            ("mod+shift+x", Format::Strike),
            ("mod+shift+p", Format::Spoiler),
        ] {
            on_key_with(shortcut, options(), move |_| format(style));
        }
        on_key("f7", move |_| b.action(Action::PasteClipboard));
        if n > 0 {
            for (key, step) in [("up", -1isize), ("down", 1)] {
                on_key_with(key, options(), move |_| {
                    selected.update(|i| *i = i.saturating_add_signed(step).min(n - 1))
                });
            }
            on_key_with("tab", options(), move |_| {
                let idx = selected.get_untracked().min(n - 1);
                b.action(Action::Complete(idx))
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
        .paste_max_size(attachments::PASTE_LIMIT)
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
        .on_selection_change(move |range: &nsh_core::element::Selection| {
            selection.replace(Some((range.start, range.end)));
        })
        .on_change(move |value: &str| {
            selected.set(0);
            b.dispatch(Cmd::SetDraft(value.into()))
        })
        .on_submit(move |_: &str| {
            let n = count.get_untracked();
            if n > 0 {
                b.action(Action::Complete(selected.get_untracked().min(n - 1)))
            } else {
                b.dispatch(Cmd::SendText)
            }
        });
    view()
        .bg(PANEL)
        .on_layout(move |rect: &Bounds<Points>| picker.composer_height.set(rect.size.height.0))
        .border_t_1()
        .border_t_color(DIVIDER)
        .px(move || px(if compact() { 6. } else { 12. }))
        .py_2()
        .child(
            view()
                .w_full()
                .max_w(px(MAX_WIDTH))
                .self_center()
                .gap_2()
                .child(context)
                .child(failure_manager(b))
                .child(dynamic(move || {
                    let (label, backup) = b.read(D::COMPOSER | D::ACTIVE_CHAT, |s| {
                        s.has_failed_draft()
                            .then(|| (s.recovery_label(), s.has_recovery()))
                    })?;
                    let controls = row().gap_2().flex_wrap().child(
                        button(label, move || b.action(Action::RecoverDraft))
                            .test_id("recover-draft"),
                    );
                    Some(if backup {
                        controls.child(
                            button("丢弃备份", move || b.action(Action::DiscardRecovery))
                                .test_id("discard-recovery"),
                        )
                    } else {
                        controls
                    })
                }))
                .child(when(
                    move || formatting.get(),
                    move || {
                        view()
                            .gap_1()
                            .child(
                                scroll()
                                    .horizontal()
                                    .h(move || px(if compact() { 44. } else { 36. }))
                                    .flex_none()
                                    .child(row().gap_1().children(Format::ALL.into_iter().map(
                                        move |(style, name, id)| {
                                            button(name, move || {
                                                if !marked.get_untracked() {
                                                    format(style)
                                                }
                                            })
                                            .test_id(id)
                                            .flex_none()
                                        },
                                    ))),
                            )
                            .child(dynamic(move || {
                                if marked.get() {
                                    return None;
                                }
                                let draft = b.read(D::COMPOSER, |s| s.draft.clone());
                                let content = timeline::preview(b, &draft)?;
                                Some(
                                    scroll().max_h(px(104.)).test_id("format-preview").child(
                                        view()
                                            .rounded_md()
                                            .bg(FIELD)
                                            .px_2()
                                            .py_1()
                                            .gap_1()
                                            .child(note("发送预览").text_color(ACCENT))
                                            .child(content),
                                    ),
                                )
                            }))
                    },
                ))
                .child(extras(b, selected, suggestions, picker.composer_height))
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
                            .mb(move || px(if compact() { 0. } else { 3. }))
                            .element_ref(&attach)
                            .test_id("attach"),
                        )
                        .child(
                            row()
                                .flex_1()
                                .min_w(px(0.))
                                .items_end()
                                .bg(move || if compact() { FIELD } else { PANEL })
                                .rounded(px(22.))
                                .pr_1()
                                .gap_1()
                                .child(
                                    editor
                                        .min_w(px(0.))
                                        .mb(move || px(if compact() { 3. } else { 0. })),
                                )
                                .child(
                                    view()
                                        .w(px(32.))
                                        .h(px(32.))
                                        .rounded_full()
                                        .flex_none()
                                        .justify_center()
                                        .items_center()
                                        .mb(move || px(if compact() { 3. } else { 0. }))
                                        .label("文字格式")
                                        .test_id("format-toggle")
                                        .bg(move || {
                                            if formatting.get() {
                                                ACTIVE
                                            } else {
                                                nsh_core::color::rgba(0x00000000).into()
                                            }
                                        })
                                        .hover(|s| s.bg(SURFACE_HOVER))
                                        .tooltip(
                                            note("文字格式与预览").bg(PANEL).p_2().rounded_md(),
                                        )
                                        .on_press(move || formatting.update(|on| *on = !*on))
                                        .child(
                                            text("Aa")
                                                .text_size(px(15.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || {
                                                    if formatting.get() { ACCENT } else { MUTED }
                                                }),
                                        ),
                                )
                                .child(
                                    picker
                                        .trigger()
                                        .mb(move || px(if compact() { 0. } else { 3. })),
                                ),
                        )
                        .child(dynamic(move || {
                            let silent = silent.get();
                            let side = px(if compact() { 44. } else { 38. });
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
                                    if !matches!(mode.get_untracked(), InputMode::Edit(_)) {
                                        b.action(Action::Silent);
                                    }
                                })
                                .on_long_press(move || {
                                    if !matches!(mode.get_untracked(), InputMode::Edit(_)) {
                                        b.action(Action::Silent);
                                    }
                                })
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

fn completion_row(
    b: Bridge,
    index: usize,
    token: String,
    label: String,
    selected: Signal<usize>,
    scroller: ElementRef,
) -> View {
    let active = move || selected.get() == index;
    // Descriptions and names can wrap. Track the measured row, not a fixed
    // stride, so keyboard navigation always reveals the selected token.
    let top = signal(None);
    effect(move || {
        if active()
            && let Some(y) = top.get()
        {
            scroller.scroll_to(Point::new(px(0.), y), false);
        }
    });
    view()
        .min_h(px(44.))
        .justify_center()
        .px_3()
        .py_1()
        .rounded_lg()
        .role(AccessibilityRole::Option)
        .accessibility_state(move || nsh_core::AccessibilityState {
            selected: active(),
            ..Default::default()
        })
        .bg(move || if active() { ACTIVE } else { PANEL })
        .hover(|s| s.bg(SURFACE_HOVER))
        .on_layout(move |bounds: &Bounds<Points>| top.set(Some(bounds.origin.y)))
        .on_press(move || b.action(Action::Complete(index)))
        .test_id(&format!("complete-{index}"))
        .child(
            text(token)
                .text_color(ACCENT)
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child((!label.is_empty()).then(|| note(label)))
}

fn extras(
    b: Bridge,
    selected: Signal<usize>,
    suggestions: Memo<Vec<(String, String)>>,
    composer_height: Signal<f32>,
) -> AnyElement {
    dynamic(move || {
        let completions = suggestions.get();
        b.read(D::CHAT_INFO | D::OVERLAY, |s| {
            if !completions.is_empty() {
                let scroller = element_ref();
                return Some(
                    view()
                        .absolute()
                        .bottom(move || px((composer_height.get() - 8.).max(58.)))
                        .left(px(8.))
                        .right(px(8.))
                        .bg(PANEL)
                        .border_1()
                        .border_color(DIVIDER)
                        .shadow_md()
                        .rounded_xl()
                        .p_1()
                        .child(
                            scroll()
                                .element_ref(&scroller)
                                .role(AccessibilityRole::Listbox)
                                .max_h(px(220.))
                                .child(view().children(completions.into_iter().enumerate().map(
                                    |(i, (token, label))| {
                                        completion_row(b, i, token, label, selected, scroller)
                                    },
                                ))),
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

#[derive(Clone, Copy)]
enum Format {
    Bold,
    Italic,
    Underline,
    Strike,
    Spoiler,
    Code,
    Pre,
    Quote,
    Fold,
    Link,
}
impl Format {
    const ALL: [(Self, &'static str, &'static str); 10] = [
        (Self::Bold, "粗体", "fmt-bold"),
        (Self::Italic, "斜体", "fmt-italic"),
        (Self::Underline, "下划线", "fmt-underline"),
        (Self::Strike, "删除线", "fmt-strike"),
        (Self::Spoiler, "剧透", "fmt-spoiler"),
        (Self::Code, "行内代码", "fmt-code"),
        (Self::Pre, "代码块", "fmt-pre"),
        (Self::Quote, "引用", "fmt-quote"),
        (Self::Fold, "折叠引用", "fmt-fold"),
        (Self::Link, "链接", "fmt-link"),
    ];

    // NSH selections and TDLib offsets count UTF-16 units. Slice Rust
    // strings only after converting both ends, including reversed selections.
    fn apply(self, draft: &str, selection: Option<(u32, u32)>) -> Option<(String, u32, u32)> {
        use teleaf_core::store::utf16_to_byte;
        let len = draft.encode_utf16().count() as u32;
        let (a, z) = selection.unwrap_or((len, len));
        let mut start = utf16_to_byte(draft, a.min(z).min(len) as usize)?;
        let mut end = utf16_to_byte(draft, a.max(z).min(len) as usize)?;
        // A drag selection often picks up a trailing space or newline. Keep
        // that whitespace outside delimiters so the send parser sees them.
        if matches!(
            self,
            Self::Bold | Self::Italic | Self::Underline | Self::Strike | Self::Spoiler
        ) {
            let raw = &draft[start..end];
            start += raw.len() - raw.trim_start().len();
            end = start + raw.trim().len();
        }
        let (before, selected, after) = (&draft[..start], &draft[start..end], &draft[end..]);
        if matches!(self, Self::Code) && selected.contains('\n') {
            return Self::Pre.apply(draft, selection);
        }
        let (open, close) = match self {
            Self::Bold => ("**", "**"),
            Self::Italic => ("*", "*"),
            Self::Underline => ("__", "__"),
            Self::Strike => ("~~", "~~"),
            Self::Spoiler => ("||", "||"),
            Self::Code => ("`", "`"),
            Self::Pre => ("```\n", "\n```"),
            Self::Quote => ("> ", ""),
            Self::Fold => (">> ", ""),
            Self::Link => ("[", "](https://)"),
        };
        let block = matches!(self, Self::Quote | Self::Fold | Self::Pre);
        // Toggle the same style without turning **bold** into ****bold****.
        // A double star is bold only, while three stars carry both styles.
        if open == close
            && let (Some(left), Some(right)) =
                (before.strip_suffix(open), after.strip_prefix(close))
            && (!matches!(self, Self::Italic)
                || (!left.ends_with('*') && !right.starts_with('*'))
                || (left.ends_with("**") && right.starts_with("**")))
        {
            let a = left.encode_utf16().count() as u32;
            return Some((
                format!("{left}{selected}{right}"),
                a,
                a + selected.encode_utf16().count() as u32,
            ));
        }
        let mut out = before.to_owned();
        if block && !before.is_empty() && !before.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(open);
        let mut a = out.encode_utf16().count() as u32;
        if matches!(self, Self::Quote | Self::Fold) {
            out.push_str(&selected.replace('\n', &format!("\n{open}")));
        } else {
            out.push_str(selected);
        }
        let mut z = out.encode_utf16().count() as u32;
        out.push_str(close);
        if matches!(self, Self::Link) && !selected.is_empty() {
            a = z + 2;
            z = a + 8;
        }
        if block && !after.is_empty() && !after.starts_with('\n') {
            out.push('\n');
        }
        out.push_str(after);
        (out.chars().count() <= 65536).then_some((out, a, z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toolbar_toggles_styles_across_lines_and_keeps_whitespace() {
        let text = "前 😀\n甲 后";
        let (draft, a, z) = Format::Spoiler.apply(text, Some((1, 7))).unwrap();
        assert_eq!(draft, "前 ||😀\n甲|| 后");
        assert_eq!(
            teleaf_core::markdown::preview(&draft).snippet(0, 80),
            "前 ██ 后"
        );
        assert_eq!(Format::Spoiler.apply(&draft, Some((a, z))).unwrap().0, text);
        let (both, a, z) = Format::Italic.apply("**甲**", Some((2, 3))).unwrap();
        assert_eq!(both, "***甲***");
        assert_eq!(
            Format::Italic.apply(&both, Some((a, z))).unwrap().0,
            "**甲**"
        );
        let (draft, _, _) = Format::Code.apply("甲\n乙", Some((0, 3))).unwrap();
        assert!(matches!(
            teleaf_core::markdown::preview(&draft)
                .info
                .extras()
                .entities[0]
                .kind,
            teleaf_core::store::EntityKind::Pre(_)
        ));
    }

    #[test]
    fn formatting_preserves_unicode_selection_and_surrounding_text() {
        assert_eq!(
            Format::Bold.apply("a😀中b", Some((4, 1))),
            Some(("a**😀中**b".into(), 3, 6))
        );
        assert!(Format::Bold.apply("a😀中b", Some((2, 3))).is_none());
        assert_eq!(
            Format::Link.apply("😀", Some((0, 2))),
            Some(("[😀](https://)".into(), 5, 13))
        );
        let (draft, _, _) = Format::Fold.apply("前甲\n乙后", Some((1, 4))).unwrap();
        assert_eq!(draft, "前\n>> 甲\n>> 乙\n后");
        assert_eq!(
            teleaf_core::markdown::preview(&draft).text,
            "前\n甲\n乙\n后"
        );
    }
}
