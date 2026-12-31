use super::*;
use teleaf_core::{
    InputMode,
    completion::{
        CommandCandidate, ComposerPopup, EmojiCandidate, InlineBotSession, InlineLayout,
        InlineResultItem, MentionCandidate, PopupMode,
    },
    store::ReplyButtonKind,
};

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
    let send_ref = element_ref();
    let send_menu = signal(false);
    let focused = signal(false);
    let selected = signal(0usize);
    let marked = use_context::<Ime>().unwrap().0;
    let popup = computed(move || {
        b.read(
            D::COMPOSER | D::OVERLAY | D::CHAT_INFO | D::CHAT_LIST | D::ACTIVE_CHAT,
            |s| s.composer_popup(),
        )
    });
    let popup_avatars = use_context::<avatar::Visible>();
    effect(move || {
        let Some(vis) = popup_avatars else {
            return;
        };
        let ids: Vec<i32> = popup.with(|p| match p.as_ref().map(|p| &p.mode) {
            Some(PopupMode::Mentions { items, .. }) => items
                .iter()
                .filter_map(|m| m.avatar_file_id)
                .take(32)
                .collect(),
            Some(PopupMode::Commands { items, .. }) => items
                .iter()
                .filter_map(|c| c.bot_avatar_file_id)
                .take(32)
                .collect(),
            Some(PopupMode::InlineBot(s)) => s
                .results
                .iter()
                .filter_map(|r| r.thumb_file_id)
                .take(32)
                .collect(),
            _ => Vec::new(),
        });
        vis.popup.set(ids);
    });
    let count = computed(move || popup.with(|p| p.as_ref().map_or(0, ComposerPopup::len)));
    let popup_open = computed(move || popup.with(Option::is_some));
    let has_commands = computed(move || {
        b.read(D::ACTIVE_CHAT | D::CHAT_INFO | D::COMPOSER, |s| {
            (s.chat_has_commands(), s.completion.command_menu_open)
        })
    });
    let menu_webapp = computed(move || {
        b.read(D::ACTIVE_CHAT | D::CHAT_INFO, |s| {
            s.store
                .active_chat
                .and_then(|id| s.store.chat(id))
                .and_then(|c| c.menu_web_app.as_ref().map(|m| m.text.clone()))
        })
    });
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
        let is_open = popup_open.get();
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
        if is_open {
            on_key_with("escape", options(), move |_| {
                b.dispatch(Cmd::DismissCompletion);
            });
        }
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
        } else if up_edit && !is_open {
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
                let idx = selected.get_untracked().min(n - 1);
                let mode = popup.with_untracked(|p| match p.as_ref().map(|p| &p.mode) {
                    Some(PopupMode::InlineBot(_)) => 1u8,
                    Some(PopupMode::Commands {
                        from_menu: true, ..
                    }) => 2u8,
                    _ => 0u8,
                });
                match mode {
                    1 => b.dispatch(Cmd::SendInlineResult(idx)),
                    2 => b.dispatch(Cmd::RunBotCommand {
                        index: idx,
                        send_now: true,
                    }),
                    _ => b.action(Action::Complete(idx)),
                }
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
                .child(dynamic(move || {
                    let sched = b.read(D::COMPOSER, |s| s.security.pending_schedule)?;
                    Some(
                        row()
                            .px_2()
                            .py_1()
                            .rounded_lg()
                            .bg(FIELD)
                            .gap_2()
                            .test_id("schedule-banner")
                            .child(icon_sized(Icon::Clock, 15., ACCENT))
                            .child(
                                text(format!("待发模式：{}", sched.label()))
                                    .text_size(px(12.5))
                                    .text_color(ACCENT)
                                    .flex_1()
                                    .truncate(),
                            )
                            .child(icon_btn(Icon::Close, "取消定时", move || {
                                b.dispatch(Cmd::SetScheduleMode(None))
                            })),
                    )
                }))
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
                .child(extras(b, selected, popup, picker.composer_height))
                .child(
                    row()
                        .items_end()
                        .gap_1()
                        .child(dynamic(move || {
                            let (available, open) = has_commands.get();
                            if !available {
                                return None;
                            }
                            let side = px(if compact() { 40. } else { 34. });
                            Some(
                                view()
                                    .w(side)
                                    .h(side)
                                    .flex_none()
                                    .rounded_full()
                                    .items_center()
                                    .justify_center()
                                    .mb(move || px(if compact() { 0. } else { 2. }))
                                    .bg(if open { ACTIVE } else { FIELD })
                                    .hover(|s| s.bg(SURFACE_HOVER))
                                    .role(AccessibilityRole::Button)
                                    .label("机器人命令菜单")
                                    .test_id("command-menu-btn")
                                    .tooltip(
                                        note("机器人命令菜单 (/)")
                                            .bg(PANEL)
                                            .border_1()
                                            .border_color(DIVIDER)
                                            .rounded_md()
                                            .px_2()
                                            .py_1(),
                                    )
                                    .on_press(move || {
                                        picker.close();
                                        files.set(false);
                                        b.dispatch(Cmd::ToggleCommandMenu);
                                    })
                                    .child(
                                        text("/")
                                            .text_size(px(16.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if open { ACCENT } else { INK }),
                                    ),
                            )
                        }))
                        .child(dynamic(move || {
                            let label = menu_webapp.get()?;
                            Some(
                                button(label, move || b.dispatch(Cmd::OpenMenuWebApp))
                                    .flex_none()
                                    .mb(move || px(if compact() { 0. } else { 2. }))
                                    .test_id("menu-webapp-btn"),
                            )
                        }))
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
                                        .mb(move || px(if compact() { 3. } else { 0. })),
                                ),
                        )
                        .child(dynamic(move || {
                            let silent = silent.get();
                            let side = px(if compact() { 44. } else { 38. });
                            let is_edit = matches!(mode.get(), InputMode::Edit(_));
                            let kind = if is_edit {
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
                                .element_ref(&send_ref)
                                .tooltip(
                                    note(if is_edit {
                                        "保存修改"
                                    } else if silent {
                                        "静音发送（右键或长按更多发送选项）"
                                    } else {
                                        "发送（右键或长按定时/在线/静音发送）"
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
                                        send_menu.set(!send_menu.get_untracked());
                                    }
                                })
                                .on_long_press(move || {
                                    if !matches!(mode.get_untracked(), InputMode::Edit(_)) {
                                        send_menu.set(true);
                                    }
                                })
                                .child(icon_sized(kind, 21., ON_BRAND))
                        })),
                ),
        )
        .child(
            nsh_base::popover()
                .anchor(send_ref)
                .placement(Placement::Top)
                .open(move || Some(send_menu.get()))
                .on_open_change(move |e: &nsh_base::PopoverEvent| {
                    if let nsh_base::PopoverEvent::OpenChange(v, _) = e {
                        send_menu.set(*v)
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
                        .min_w(px(184.))
                        .test_id("send-options-menu")
                        .child(dynamic(move || {
                            button(
                                if silent.get() {
                                    "取消静音发送"
                                } else {
                                    "静音发送"
                                },
                                move || {
                                    send_menu.set(false);
                                    b.action(Action::Silent);
                                },
                            )
                        }))
                        .child(
                            button("10 分钟后定时发送", move || {
                                send_menu.set(false);
                                let at = (teleaf_core::store::unix_now() + 600) as i32;
                                b.dispatch(Cmd::SetScheduleMode(Some(
                                    teleaf_core::security::SchedulingMode::SendAtDate(at),
                                )));
                            })
                            .test_id("schedule-10m"),
                        )
                        .child(
                            button("1 小时后定时发送", move || {
                                send_menu.set(false);
                                let at = (teleaf_core::store::unix_now() + 3600) as i32;
                                b.dispatch(Cmd::SetScheduleMode(Some(
                                    teleaf_core::security::SchedulingMode::SendAtDate(at),
                                )));
                            })
                            .test_id("schedule-1h"),
                        )
                        .child(
                            button("对方在线时发送", move || {
                                send_menu.set(false);
                                b.dispatch(Cmd::SetScheduleMode(Some(
                                    teleaf_core::security::SchedulingMode::SendWhenOnline,
                                )));
                            })
                            .test_id("schedule-online"),
                        )
                        .child(
                            button("定时消息队列", move || {
                                send_menu.set(false);
                                b.dispatch(Cmd::OpenScheduledMessages);
                            })
                            .test_id("schedule-queue"),
                        ),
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
                        .child(
                            button("投票", move || {
                                files.set(false);
                                b.dispatch(Cmd::OpenPollCreator);
                            })
                            .test_id("attach-poll"),
                        )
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

fn tracked_option_row(
    index: usize,
    selected: Signal<usize>,
    scroller: ElementRef,
    on_press: impl Fn() + 'static,
) -> View {
    let active = move || selected.get() == index;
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
        .px_2()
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
        .on_press(on_press)
        .test_id(&format!("complete-{index}"))
}

fn mention_row(
    b: Bridge,
    index: usize,
    m: MentionCandidate,
    selected: Signal<usize>,
    scroller: ElementRef,
) -> View {
    let role_badge = m.role.badge();
    let handle_text = if !m.username.is_empty() {
        format!("@{}", m.username)
    } else {
        "按姓名提及".into()
    };
    tracked_option_row(index, selected, scroller, move || {
        b.action(Action::Complete(index))
    })
    .child(
        row()
            .gap_2()
            .items_center()
            .child(avatar::chat_face(
                b,
                m.user_id,
                &m.name,
                m.avatar_file_id,
                m.online,
                32.,
                PANEL,
            ))
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        row()
                            .gap_1()
                            .items_center()
                            .child(
                                text(m.name)
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(INK)
                                    .truncate(),
                            )
                            .child(role_badge.map(|badge| {
                                text(badge)
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ACCENT)
                                    .bg(FIELD)
                                    .px_1()
                                    .rounded_md()
                            })),
                    )
                    .child(
                        note(handle_text)
                            .text_color(if !m.username.is_empty() {
                                ACCENT
                            } else {
                                MUTED
                            })
                            .truncate(),
                    ),
            ),
    )
}

fn command_row(
    b: Bridge,
    index: usize,
    c: CommandCandidate,
    from_menu: bool,
    selected: Signal<usize>,
    scroller: ElementRef,
) -> View {
    let bot_label = if !c.bot_username.is_empty() {
        c.bot_username.clone()
    } else {
        "B".into()
    };
    tracked_option_row(index, selected, scroller, move || {
        if from_menu {
            b.dispatch(Cmd::RunBotCommand {
                index,
                send_now: true,
            });
        } else {
            b.action(Action::Complete(index));
        }
    })
    .child(
        row()
            .gap_2()
            .items_center()
            .child(
                (c.bot_user_id > 0)
                    .then(|| avatar::face(b, c.bot_user_id, &bot_label, c.bot_avatar_file_id, 28.)),
            )
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        text(c.insert)
                            .text_size(px(13.5))
                            .text_color(ACCENT)
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .child((!c.description.is_empty()).then(|| note(c.description).truncate())),
            )
            .child(
                button("填入", move || {
                    b.dispatch(Cmd::RunBotCommand {
                        index,
                        send_now: false,
                    });
                })
                .flex_none()
                .test_id(&format!("cmd-fill-{index}")),
            ),
    )
}

fn emoji_row(
    b: Bridge,
    index: usize,
    e: EmojiCandidate,
    selected: Signal<usize>,
    scroller: ElementRef,
) -> View {
    tracked_option_row(index, selected, scroller, move || {
        b.action(Action::Complete(index))
    })
    .child(
        row()
            .gap_2()
            .items_center()
            .child(text(e.emoji).text_size(px(20.)))
            .child(note(e.shortcode)),
    )
}

fn inline_thumb(b: Bridge, item: &InlineResultItem, size: f32) -> View {
    let has_emoji = !item.emoji.is_empty();
    let fallback_label = if has_emoji {
        item.emoji.clone()
    } else {
        item.kind.label().to_owned()
    };
    let font_size = if has_emoji { 24. } else { 11. };
    let box_view = view()
        .w(px(size))
        .h(px(size))
        .flex_none()
        .rounded_lg()
        .overflow_hidden()
        .bg(FIELD)
        .items_center()
        .justify_center();
    let Some(file_id) = item.thumb_file_id else {
        return box_view.child(
            text(fallback_label)
                .text_size(px(font_size))
                .text_color(MUTED),
        );
    };
    box_view.child(
        when(
            move || b.avatar_ready(file_id),
            move || {
                b.avatar(file_id).map(|src| {
                    image(src)
                        .object_fit(nsh_core::ResizeMode::Cover)
                        .w_full()
                        .h_full()
                })
            },
        )
        .otherwise(move || {
            text(fallback_label.clone())
                .text_size(px(font_size))
                .text_color(MUTED)
        }),
    )
}

fn inline_bot_body(
    b: Bridge,
    session: InlineBotSession,
    selected: Signal<usize>,
    scroller: ElementRef,
) -> View {
    let mut container = view().gap_1();
    if let Some(btn) = session.button {
        container = container.child(
            button(btn.text, move || b.dispatch(Cmd::TriggerInlineBotButton))
                .w_full()
                .test_id("inline-bot-btn"),
        );
    }
    if session.results.is_empty() {
        let msg = if session.loading {
            "正在向机器人查询结果…"
        } else if session.failed {
            "行内查询失败，请稍后重试"
        } else {
            "暂无匹配的行内结果"
        };
        return container.child(note(msg).px_2().py_3().self_center());
    }
    let has_more = !session.next_offset.is_empty() && !session.loading;
    let body = match session.layout {
        InlineLayout::Grid => {
            let mut grid = view().gap_1();
            for chunk in session
                .results
                .into_iter()
                .enumerate()
                .collect::<Vec<_>>()
                .chunks(3)
            {
                grid = grid.child(row().gap_1().children(chunk.iter().map(|(i, item)| {
                    let index = *i;
                    let active = move || selected.get() == index;
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .p_1()
                        .rounded_lg()
                        .items_center()
                        .gap_1()
                        .role(AccessibilityRole::Option)
                        .accessibility_state(move || nsh_core::AccessibilityState {
                            selected: active(),
                            ..Default::default()
                        })
                        .bg(move || if active() { ACTIVE } else { FIELD })
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .test_id(&format!("complete-{index}"))
                        .on_press(move || b.dispatch(Cmd::SendInlineResult(index)))
                        .child(inline_thumb(b, item, 64.))
                        .child(
                            text(item.title.clone())
                                .text_size(px(11.))
                                .text_color(MUTED)
                                .truncate(),
                        )
                })));
            }
            grid
        }
        InlineLayout::List => {
            view()
                .gap(px(2.))
                .children(session.results.into_iter().enumerate().map(|(i, item)| {
                    let kind_tag = item.kind.label();
                    let thumb = inline_thumb(b, &item, 40.);
                    tracked_option_row(i, selected, scroller, move || {
                        b.dispatch(Cmd::SendInlineResult(i))
                    })
                    .child(
                        row().gap_2().items_center().child(thumb).child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    row()
                                        .gap_1()
                                        .items_center()
                                        .child(
                                            text(item.title)
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(INK)
                                                .truncate(),
                                        )
                                        .child(
                                            text(kind_tag)
                                                .text_size(px(10.))
                                                .text_color(MUTED)
                                                .bg(FIELD)
                                                .px_1()
                                                .rounded_md(),
                                        ),
                                )
                                .child(
                                    (!item.description.is_empty())
                                        .then(|| note(item.description).truncate()),
                                ),
                        ),
                    )
                }))
        }
    };
    container = container.child(body);
    if has_more {
        container = container.child(
            button("加载更多结果", move || {
                b.dispatch(Cmd::LoadMoreInlineResults)
            })
            .self_center()
            .test_id("inline-load-more"),
        );
    }
    container
}

fn reply_button_label(button: &teleaf_core::store::ReplyButton) -> String {
    match &button.kind {
        ReplyButtonKind::Text => button.text.clone(),
        ReplyButtonKind::RequestPhoneNumber => format!("📞 {}", button.text),
        ReplyButtonKind::RequestPoll { .. } => format!("📊 {}", button.text),
        ReplyButtonKind::WebApp(_) => format!("🌐 {}", button.text),
    }
}

fn extras(
    b: Bridge,
    selected: Signal<usize>,
    popup: Memo<Option<ComposerPopup>>,
    composer_height: Signal<f32>,
) -> AnyElement {
    dynamic(move || {
        let current = popup.get();
        b.read(D::CHAT_INFO | D::OVERLAY, |s| {
            if let Some(p) = current {
                let scroller = element_ref();
                let header_title = p.title();
                let body = match p.mode {
                    PopupMode::Mentions { items, loading, .. } => {
                        if items.is_empty() && loading {
                            view().child(note("正在搜索群成员…").px_2().py_3().self_center())
                        } else {
                            view().children(
                                items
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, m)| mention_row(b, i, m, selected, scroller)),
                            )
                        }
                    }
                    PopupMode::Commands {
                        items, from_menu, ..
                    } => view().children(
                        items
                            .into_iter()
                            .enumerate()
                            .map(|(i, c)| command_row(b, i, c, from_menu, selected, scroller)),
                    ),
                    PopupMode::Emoji { items, .. } => view().children(
                        items
                            .into_iter()
                            .enumerate()
                            .map(|(i, e)| emoji_row(b, i, e, selected, scroller)),
                    ),
                    PopupMode::InlineBot(session) => {
                        inline_bot_body(b, session, selected, scroller)
                    }
                };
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
                        .gap_1()
                        .test_id("composer-popup")
                        .child(
                            row()
                                .px_2()
                                .py(px(2.))
                                .items_center()
                                .child(
                                    text(header_title)
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(MUTED)
                                        .flex_1()
                                        .truncate(),
                                )
                                .child(
                                    icon_btn(Icon::Close, "关闭浮窗", move || {
                                        b.dispatch(Cmd::DismissCompletion)
                                    })
                                    .test_id("popup-close"),
                                ),
                        )
                        .child(
                            scroll()
                                .element_ref(&scroller)
                                .role(AccessibilityRole::Listbox)
                                .max_h(px(260.))
                                .child(body),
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
                        row().gap_1().children(keys.iter().map(|btn| {
                            let i = index;
                            index += 1;
                            let label = reply_button_label(btn);
                            action(b, &label, Action::BotSend(i)).flex_1()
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
