use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Width {
    Compact,
    Split,
    Wide,
}

#[derive(Clone, Copy)]
pub(super) struct DockedPicker(pub(super) Memo<bool>);

pub fn shell(b: Bridge) -> AnyElement {
    let options = settings::Options::load(b);
    let marked = signal(false);
    provide_context(Ime(marked));
    on_key("f9", move |_| {
        if marked.get_untracked() {
            return;
        }
        if b.read(D::OVERLAY, |s| s.proxy.open) {
            overlays::dismiss(b, Layer::Proxy);
        } else {
            b.dispatch(Cmd::OpenProxySettings);
        }
    });

    let ready = computed(move || {
        b.read(D::AUTH, |s| {
            s.demo || (s.auth.state == "authorizationStateReady" && s.auth.setup.is_none())
        })
    });
    let locked = computed(move || b.read(D::AUTH, |s| s.security.locked));
    let unlock_input = signal(String::new());
    keyboard_avoiding_view()
        .bg(BG)
        .text_color(INK)
        .text_size(px(14.5))
        .child(when(
            move || !locked.get() && b.read(D::OVERLAY, |s| s.proxy.open && !s.show_settings),
            move || {
                overlays::sheet(b, "代理设置", proxy::panel(b), move || {
                    overlays::dismiss(b, Layer::Proxy)
                })
            },
        ))
        .child(overlays::notices(b))
        .child(dynamic(move || {
            if locked.get() {
                view()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .test_id("lock-screen")
                    .child(
                        view()
                            .w_full()
                            .max_w(px(360.))
                            .p_6()
                            .gap_3()
                            .bg(PANEL)
                            .rounded_2xl()
                            .border_1()
                            .border_color(DIVIDER)
                            .shadow_md()
                            .child(
                                row()
                                    .gap_3()
                                    .items_center()
                                    .child(chrome::mark(36.))
                                    .child(heading("Teleaf 已锁定").text_size(px(18.))),
                            )
                            .child(note("请输入本地锁屏密码以继续使用"))
                            .child(
                                field("本地锁屏密码")
                                    .masked(true)
                                    .auto_focus(true)
                                    .max_length(64)
                                    .test_id("unlock-input")
                                    .value(move || unlock_input.get())
                                    .on_change(move |v: &str| unlock_input.set(v.to_owned()))
                                    .on_submit(move |_: &str| {
                                        let code = unlock_input.get_untracked();
                                        unlock_input.set(String::new());
                                        b.dispatch(Cmd::UnlockApp(code));
                                    }),
                            )
                            .child(
                                btn_primary("解锁", move || {
                                    let code = unlock_input.get_untracked();
                                    unlock_input.set(String::new());
                                    b.dispatch(Cmd::UnlockApp(code));
                                })
                                .test_id("unlock-submit"),
                            ),
                    )
                    .into_element()
            } else if ready.get() {
                workspace(b, options)
            } else {
                auth::login(b)
            }
        }))
        .into_element()
}

fn workspace(b: Bridge, options: settings::Options) -> AnyElement {
    if !cfg!(target_os = "windows") && b.read(D::default(), |s| !s.demo && s.notifications.enabled)
    {
        drop(request_notification_permission());
    }
    let desktop = use_context::<DesktopWindow>();
    let split_at = if desktop.is_some() {
        columns::TWO_COLUMNS
    } else {
        COMPACT
    };
    let width = computed(move || match columns::available() {
        w if w < split_at => Width::Compact,
        w if w < columns::THREE_COLUMNS => Width::Split,
        _ => Width::Wide,
    });
    let active = computed(move || b.read(D::ACTIVE_CHAT | D::CHAT_LIST, |s| s.store.active_chat));
    let info = computed(move || b.read(D::CHAT_INFO | D::OVERLAY, |s| s.show_chat_info));
    let sidebar = computed(move || b.read(D::CHAT_LIST | D::ACTIVE_CHAT, |s| !s.sidebar_hidden));
    // A desktop chat stays mounted underneath the drawer. Docking the list
    // is independent of keeping the native window above other apps.
    let docked = options.docked;
    let settings = settings::Navigation::new(b);
    let overlay_list =
        computed(move || desktop.is_some() && (width.get() == Width::Compact || !docked.get()));
    let in_chat = signal(false);
    if !b.read(D::default(), |s| s.demo) {
        let last_badge = stored(None::<u32>);
        effect(move || {
            let unread = b.read(D::CHAT_LIST, |s| s.store.badge_unread());
            if last_badge.get() != Some(unread) {
                last_badge.replace(Some(unread));
                set_badge(unread);
            }
        });
        cleanup(|| set_badge(0));
    }
    spawn(async move {
        loop {
            let id = next_notification_press().await;
            if let Some(chat_id) = id
                .rsplit_once(':')
                .and_then(|(_, chat)| chat.parse::<i64>().ok())
            {
                batch(|| {
                    b.dispatch(Cmd::CloseOverlays);
                    b.dispatch(Cmd::SelectChat(chat_id));
                    in_chat.set(true);
                });
            }
        }
    });
    let searching = signal(None::<i64>);
    let info_media_tab = signal(None::<teleaf_core::parity::MediaFilter>);
    let emoji = signal(false);
    let picker_mode = signal(picker::Mode::Sidebar);
    let menu_point = message_menu::MenuPoint(signal(None));
    provide_context(menu_point);
    let selecting = signal(false);
    effect(move || b.dispatch(Cmd::SetChatInfoModal(width.get() != Width::Wide)));
    let layer = computed(move || {
        b.read(D::OVERLAY, |s| {
            s.active_overlay().filter(|l| *l != Layer::ChatInfo)
        })
    });
    let reacting = computed(move || {
        b.read(D::COMPOSER, |s| {
            matches!(s.input_mode, teleaf_core::InputMode::React(_))
        })
    });
    let results = computed(move || b.read(D::TIMELINE, |s| s.show_search));
    let search_open = computed(move || {
        searching.get().is_some()
            || (results.get() && !(info.get() && info_media_tab.get().is_some()))
    });
    let multi = computed(move || b.read(D::TIMELINE | D::OVERLAY, |s| !s.multi_select.is_empty()));
    let selection = computed(move || selecting.get() || multi.get());
    effect(move || {
        if search_open.get() && selection.get_untracked() {
            selecting.set(false);
            b.action(Action::MultiClear);
        }
    });
    let close_picker = move || {
        emoji.set(false);
        overlays::dismiss(b, Layer::Stickers);
    };
    effect(move || {
        if selection.get() {
            close_picker();
            if search_open.get_untracked() {
                search::close(b, searching);
            }
        }
    });
    effect(move || {
        let chat = active.get();
        emoji.set(false);
        picker_mode.set(picker::Mode::Sidebar);
        selecting.set(false);
        info_media_tab.set(None);
        if searching.get_untracked() != chat {
            searching.set(None);
        }
    });
    effect(move || {
        if !info.get() && info_media_tab.get_untracked().is_some() {
            info_media_tab.set(None);
            if searching.get_untracked().is_none() {
                b.dispatch(Cmd::ClearSearch);
            }
        }
    });
    effect(move || {
        if multi.get() {
            selecting.set(false);
        }
    });
    let list_only = computed(move || {
        if overlay_list.get() {
            active.get().is_none() && width.get() == Width::Compact
        } else {
            width.get() == Width::Compact && (!in_chat.get() || active.get().is_none())
        }
    });
    let sidebar_visible = computed(move || {
        list_only.get()
            || active.get().is_none()
            || (!overlay_list.get() && width.get() != Width::Compact && sidebar.get())
    });
    // The picker and details share the third column. A hover preview never
    // changes the width of the chat, even when there's room for a sidebar.
    let columns = computed(move || {
        let right = if info.get() {
            320.
        } else if picker_mode.get() == picker::Mode::Sidebar
            && (emoji.get() || b.read(D::OVERLAY, |s| s.sticker_picker))
        {
            picker::WIDTH
        } else {
            0.
        };
        columns::Columns::fit(
            columns::available(),
            options.sidebar_share.get(),
            sidebar_visible.get(),
            right,
        )
    });
    let picker_width = computed(move || if info.get() { 0. } else { columns.get().right });
    let chats_open = computed(move || {
        overlay_list.get()
            && active.get().is_some()
            && (!in_chat.get() || layer.get() == Some(Layer::QuickSwitcher))
    });
    let close_chats = move || {
        batch(|| {
            if layer.get_untracked() == Some(Layer::QuickSwitcher) {
                overlays::dismiss(b, Layer::QuickSwitcher);
            }
            in_chat.set(true);
        });
    };
    let toggle_chats = move || {
        if active.get_untracked().is_none() {
            return;
        }
        if overlay_list.get_untracked() {
            if chats_open.get_untracked() {
                close_chats();
            } else {
                close_picker();
                in_chat.set(false);
            }
        } else if desktop.is_some() {
            docked.set(false);
        } else if width.get_untracked() != Width::Compact {
            b.dispatch(Cmd::ToggleSidebar);
        }
    };
    let drawer = computed(move || width.get() != Width::Wide && info.get());
    let hidden = computed(move || {
        list_only.get()
            || b.read(D::OVERLAY, |s| s.show_settings)
            || matches!(layer.get(), Some(Layer::Preview | Layer::InstantView))
    });
    avatar::track(b, computed(move || !hidden.get()));
    effect(move || {
        if hidden.get() && active.get().is_some() {
            b.dispatch(Cmd::ReportVisibleMedia(Vec::new()));
            b.dispatch(Cmd::ReportVisibleMessages(Vec::new()));
        }
    });
    let marked = use_context::<Ime>().map_or_else(
        || {
            let m = signal(false);
            provide_context(Ime(m));
            m
        },
        |ime| ime.0,
    );
    let video_player = timeline::VideoPlayer(signal(None));
    provide_context(video_player);
    let highlight = timeline::MessageHighlight(signal(timeline::HighlightMode::Off));
    provide_context(highlight);
    let video_open = computed(move || video_player.0.with(Option::is_some));
    let modal_dialog_open = computed(move || {
        video_open.get()
            || reacting.get()
            || match layer.get() {
                None | Some(Layer::Stickers) => false,
                Some(Layer::QuickSwitcher) => !sidebar_visible.get() && !chats_open.get(),
                Some(Layer::ActionMenu) => desktop.is_none() && width.get() == Width::Compact,
                Some(_) => true,
            }
    });
    provide_context(DockedPicker(computed(move || {
        picker_width.get() > 0. && !modal_dialog_open.get() && !chats_open.get() && !selection.get()
    })));
    let back = move || {
        if video_open.get_untracked() {
            video_player.0.set(None);
        } else if layer.get_untracked() == Some(Layer::Settings) {
            settings.back(b);
        } else if let Some(open) = layer.get_untracked() {
            overlays::dismiss(b, open);
        } else if chats_open.get_untracked() {
            close_chats();
        } else if emoji.get_untracked() {
            emoji.set(false);
        } else if reacting.get_untracked() {
            b.action(Action::Cancel);
        } else if search_open.get_untracked() {
            search::close(b, searching);
        } else if selection.get_untracked() {
            selecting.set(false);
            b.action(Action::MultiClear);
        } else if info.get_untracked() {
            b.dispatch(Cmd::ToggleChatInfo);
        } else {
            use teleaf_core::InputMode;
            match b.read(D::default(), |s| s.input_mode) {
                InputMode::Reply(_) => b.dispatch(Cmd::SetInputMode(InputMode::Send)),
                InputMode::Edit(_) => b.action(Action::Cancel),
                _ if desktop.is_none()
                    && width.get_untracked() == Width::Compact
                    && !list_only.get_untracked() =>
                {
                    b.action(Action::Back);
                    in_chat.set(false);
                }
                _ if b.read(D::default(), |s| s.selected_message.is_some()) => {
                    b.dispatch(Cmd::SelectMessage(None));
                }
                _ => return false,
            }
        }
        true
    };
    on_back_press(back);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use nsh_core::{
            desktop::MenuRole,
            element::desktop::{MenuItem as Item, set_application_menu},
        };
        let allowed = move || {
            !marked.get_untracked()
                && !video_open.get_untracked()
                && layer.get_untracked().is_none()
                && !reacting.get_untracked()
                && !search_open.get_untracked()
        };
        set_application_menu(vec![
            Item::submenu(
                "Teleaf",
                [
                    Item::new("设置").shortcut("mod+,").on_select(move || {
                        if allowed() {
                            b.dispatch(Cmd::OpenStorageStats)
                        }
                    }),
                    Item::role(MenuRole::Hide),
                    Item::role(MenuRole::Quit),
                ],
            ),
            Item::submenu(
                "编辑",
                [
                    MenuRole::Undo,
                    MenuRole::Redo,
                    MenuRole::Cut,
                    MenuRole::Copy,
                    MenuRole::Paste,
                    MenuRole::SelectAll,
                ]
                .map(Item::role),
            ),
            Item::submenu(
                "会话",
                [
                    Item::new("搜索与快速切换")
                        .shortcut("mod+k")
                        .on_select(move || {
                            if allowed() {
                                b.dispatch(Cmd::OpenQuickSwitcher)
                            }
                        }),
                    Item::new("会话内搜索")
                        .shortcut("mod+f")
                        .on_select(move || {
                            if allowed()
                                && active.get_untracked().is_some()
                                && !list_only.get_untracked()
                            {
                                searching.set(active.get_untracked())
                            }
                        }),
                    Item::new("打开收藏夹")
                        .shortcut("mod+0")
                        .on_select(move || {
                            if allowed() {
                                b.action(Action::Saved);
                                in_chat.set(true);
                            }
                        }),
                    Item::new("发送文件…").shortcut("mod+o").on_select(move || {
                        if allowed() && active.get_untracked().is_some() {
                            attachments::pick(b, Some(false))
                        }
                    }),
                    Item::new("切换侧栏").shortcut("mod+b").on_select(move || {
                        if allowed() {
                            toggle_chats();
                        }
                    }),
                    Item::new("会话详情").shortcut("mod+.").on_select(move || {
                        if allowed() && active.get_untracked().is_some() {
                            b.dispatch(Cmd::ToggleChatInfo)
                        }
                    }),
                ],
            ),
            Item::submenu(
                "帮助",
                [
                    Item::new("快捷键与使用指南")
                        .shortcut("mod+/")
                        .on_select(move || {
                            if allowed() {
                                b.action(Action::Help)
                            }
                        }),
                    Item::new("代理设置")
                        .shortcut("f9")
                        .on_select(move || b.dispatch(Cmd::OpenProxySettings)),
                ],
            ),
        ]);
        cleanup(|| set_application_menu(None));
    }
    effect(move || {
        if marked.get() {
            return;
        }
        let always = || KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        };
        if video_open.get() {
            return;
        }
        if layer.get() == Some(Layer::QuickSwitcher) {
            on_key("mod+k", move |_| overlays::dismiss(b, Layer::QuickSwitcher));
        } else if layer.get().is_none() && !reacting.get() && !search_open.get() {
            on_key("mod+k", move |_| b.dispatch(Cmd::OpenQuickSwitcher));
            on_key("mod+,", move |_| b.dispatch(Cmd::OpenStorageStats));
            on_key("mod+0", move |_| {
                b.action(Action::Saved);
                in_chat.set(true);
            });
            on_key("mod+/", move |_| b.action(Action::Help));
            on_key("f1", move |_| b.action(Action::Help));
            on_key("mod+o", move |_| {
                if active.get_untracked().is_some() {
                    attachments::pick(b, Some(false));
                }
            });
            on_key("mod+shift+o", move |_| {
                if active.get_untracked().is_some() {
                    attachments::pick(b, Some(true));
                }
            });
            on_key_with("mod+b", always(), move |_| toggle_chats());
            on_key("mod+.", move |_| {
                if active.get_untracked().is_some() {
                    b.dispatch(Cmd::ToggleChatInfo);
                }
            });
            on_key("mod+f", move |_| {
                if active.get_untracked().is_some() && !list_only.get_untracked() {
                    searching.set(active.get_untracked());
                }
            });

            // Desktop chat & folder navigation (active even while composer is focused).
            on_key_with("alt+up", always(), move |_| {
                b.dispatch(Cmd::StepChat(-1));
                in_chat.set(true);
            });
            on_key_with("alt+down", always(), move |_| {
                b.dispatch(Cmd::StepChat(1));
                in_chat.set(true);
            });
            on_key_with("ctrl+tab", always(), move |_| {
                b.dispatch(Cmd::StepFolder(1))
            });
            on_key_with("ctrl+shift+tab", always(), move |_| {
                b.dispatch(Cmd::StepFolder(-1))
            });

            if chats_open.get() || emoji.get() {
                on_key_with("escape", always(), move |_| {
                    back();
                });
                return;
            }

            // TUI power-user single-key bindings (default `When` automatically yields to focused Inputs!).
            on_key("[", move |_| b.dispatch(Cmd::StepFolder(-1)));
            on_key("]", move |_| b.dispatch(Cmd::StepFolder(1)));
            on_key("up", move |_| {
                highlight.0.set(timeline::HighlightMode::Keyboard);
                b.dispatch(Cmd::StepMessage(-1));
            });
            on_key("k", move |_| {
                highlight.0.set(timeline::HighlightMode::Keyboard);
                b.dispatch(Cmd::StepMessage(-1));
            });
            on_key("down", move |_| {
                highlight.0.set(timeline::HighlightMode::Keyboard);
                b.dispatch(Cmd::StepMessage(1));
            });
            on_key("j", move |_| {
                highlight.0.set(timeline::HighlightMode::Keyboard);
                b.dispatch(Cmd::StepMessage(1));
            });
            on_key("/", move |_| {
                if active.get_untracked().is_some() && !list_only.get_untracked() {
                    searching.set(active.get_untracked());
                }
            });
            on_key("r", move |_| b.action(Action::Reply));
            on_key("e", move |_| b.action(Action::Edit));
            on_key("f", move |_| b.action(Action::Forward));
            on_key("shift+s", move |_| b.action(Action::SaveMessage));
            on_key("shift+d", move |_| b.action(Action::Repeat));
            on_key("d", move |_| b.action(Action::Delete));
            on_key("c", move |_| b.action(Action::Copy));
            on_key("y", move |_| b.action(Action::Copy));
            on_key("x", move |_| b.action(Action::React));
            on_key("v", move |_| b.action(Action::Preview));
            on_key("o", move |_| b.action(Action::OpenExternal));
            on_key("shift+e", move |_| media_viewer::save_selected(b));
            on_key("shift+v", move |_| b.action(Action::ToggleMultiSelect));
            on_key("shift+j", move |_| b.dispatch(Cmd::JumpToQuote));
            on_key("b", move |_| b.dispatch(Cmd::ReturnFromQuote));
            on_key("p", move |_| b.dispatch(Cmd::JumpToPinned));
            on_key("shift+p", move |_| b.action(Action::TogglePin));
            on_key("shift+m", move |_| b.action(Action::ToggleMute));
            on_key("shift+f", move |_| b.action(Action::Folders));
            on_key("shift+i", move |_| b.dispatch(Cmd::ToggleChatInfo));
            on_key("shift+t", move |_| b.dispatch(Cmd::OpenTopics));
            on_key("shift+c", move |_| b.action(Action::CommentThread));
            on_key("shift+l", move |_| b.action(Action::OpenMessageLink));
            on_key("shift+b", move |_| b.action(Action::InlineButtons));
            on_key("g", move |_| b.dispatch(Cmd::LoadOlderHistory));
            on_key("shift+g", move |_| b.dispatch(Cmd::ScrollToBottom));
            if !drawer.get() && !list_only.get() {
                on_key("space", move |_| {
                    if !selection.get_untracked() {
                        b.action(Action::ToggleSpoiler);
                        return;
                    }
                    let Some((id, last)) = b.read(D::default(), |s| {
                        let id = s.selected_message?;
                        Some((id, s.multi_select.as_slice() == [id]))
                    }) else {
                        return;
                    };
                    // Keep keyboard selection active at zero, so the next Space
                    // reselects the message instead of exposing a spoiler.
                    if last {
                        selecting.set(true);
                    }
                    b.dispatch(Cmd::ToggleSelection(id));
                });
            }
        }
        if !modal_dialog_open.get() {
            on_key_with("escape", always(), move |_| {
                back();
            });
        }
    });
    // Only rebuild navigation when switching to or from a single-pane
    // mobile layout. Resizing a desktop chat must keep its editors mounted.
    let compact_navigation = computed(move || desktop.is_none() && width.get() == Width::Compact);
    view()
        .flex_1()
        .child(desktop.map(|d| chrome::title(b, d, active, overlay_list)))
        .child(dynamic(move || {
            let (call, has_audio) = b.read(D::ACTIVE_CHAT | D::OVERLAY | D::NOTICE, |s| {
                Some((s.calls.active_call.clone()?, s.calls.has_audio_backend()))
            })?;
            let status = call.phase.label(call.is_outgoing);
            let incoming_pending =
                !call.is_outgoing && call.phase == teleaf_core::calls::CallPhase::Pending;
            let title = if has_audio {
                format!("语音通话 · {} · {status}", call.peer_name)
            } else {
                format!(
                    "收到语音通话提醒 · {}（当前轻量版暂不支持通话音频，请在手机端接听）",
                    call.peer_name
                )
            };
            Some(
                row()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .bg(ACTIVE)
                    .border_b_1()
                    .border_b_color(DIVIDER)
                    .test_id("call-banner")
                    .child(icon_sized(Icon::Mic, 16., ACCENT))
                    .child(
                        text(title)
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(INK)
                            .flex_1()
                            .truncate(),
                    )
                    .child((has_audio && incoming_pending).then(|| {
                        btn_primary("接听", move || b.dispatch(Cmd::AcceptVoiceCall))
                            .test_id("call-accept-btn")
                    }))
                    .child(has_audio.then(|| {
                        button(
                            if call.muted { "取消静音" } else { "静音" },
                            move || b.dispatch(Cmd::ToggleCallMute),
                        )
                        .test_id("call-mute-btn")
                    }))
                    .child(
                        btn_danger(if has_audio { "挂断" } else { "拒接" }, move || {
                            b.dispatch(Cmd::DiscardVoiceCall)
                        })
                        .test_id("call-hangup-btn"),
                    ),
            )
        }))
        .child(dynamic(move || {
            let compact = compact_navigation.get();
            let single = list_only.get();
            let mut body = view().flex_1().flex_row().bg(BG).child(when(
                move || sidebar_visible.get(),
                move || {
                    let side = chat_list::sidebar(b, in_chat, searching, None);
                    if compact || single {
                        side.flex_1()
                    } else {
                        side.w(move || px(columns.get().left))
                            .flex_none()
                            .border_r_1()
                            .border_r_color(DIVIDER)
                    }
                },
            ));
            if !single {
                body = body.child(dynamic(move || match active.get() {
                    Some(id) => {
                        let drag = signal(false);
                        let nav = if compact {
                            icon_btn(Icon::Back, "返回会话列表", move || {
                                back();
                            })
                            .test_id("back-list")
                        } else {
                            icon_btn_state(
                                Icon::Sidebar,
                                "切换侧栏",
                                move || chats_open.get() || (desktop.is_none() && !sidebar.get()),
                                toggle_chats,
                            )
                            .test_id("sidebar-toggle")
                        };
                        let bar = chrome::toolbar(
                            view()
                                .child(nav)
                                .child(dynamic(move || {
                                    b.read(D::CHAT_INFO | D::CHAT_LIST, |s| {
                                        let c = s.store.chat(id)?;
                                        let typing = !c.typing.is_empty();
                                        let now = teleaf_core::store::unix_now();
                                        let online = s.store.chat_status(c).is_online(now);
                                        let raw_status = if typing {
                                            c.typing.clone()
                                        } else if online {
                                            "在线".into()
                                        } else {
                                            let label = s.store.chat_status_label(c, now);
                                            if !label.is_empty() {
                                                label
                                            } else if !c.subtitle.is_empty() {
                                                c.subtitle.clone()
                                            } else if c.is_forum && !c.topics.is_empty() {
                                                format!("{} 个话题", c.topics.len())
                                            } else if c.is_forum {
                                                "论坛群组".into()
                                            } else if c.is_channel {
                                                "频道".into()
                                            } else {
                                                String::new()
                                            }
                                        };
                                        let mut title_stack =
                                            view().flex_1().min_w(px(0.)).justify_center().child(
                                                heading(&c.title)
                                                    .text_size(px(15.))
                                                    .test_id("room-title")
                                                    .truncate(),
                                            );
                                        if !raw_status.is_empty() {
                                            title_stack = title_stack.child(
                                                note(raw_status).truncate().text_color(
                                                    if typing || online { ACCENT } else { MUTED },
                                                ),
                                            );
                                        }
                                        Some(
                                            row()
                                                .flex_1()
                                                .min_w(px(0.))
                                                .gap_2()
                                                .test_id(if desktop.is_some() {
                                                    "details-open"
                                                } else {
                                                    "room-profile"
                                                })
                                                .on_press(move || b.dispatch(Cmd::ToggleChatInfo))
                                                .child(avatar::chat(b, &s.store, c, 38., PANEL))
                                                .child(title_stack),
                                        )
                                    })
                                }))
                                .child(
                                    icon_btn_state(
                                        Icon::Search,
                                        "会话内搜索",
                                        move || search_open.get(),
                                        move || {
                                            if search_open.get_untracked() {
                                                search::close(b, searching);
                                            } else {
                                                searching.set(active.get_untracked());
                                            }
                                        },
                                    )
                                    .test_id("find"),
                                )
                                .child(
                                    icon_btn_state(
                                        Icon::Select,
                                        "多选消息",
                                        move || selection.get(),
                                        move || {
                                            if selection.get_untracked() {
                                                selecting.set(false);
                                                b.action(Action::MultiClear)
                                            } else {
                                                selecting.set(true)
                                            }
                                        },
                                    )
                                    .test_id("multi"),
                                )
                                .child(desktop.is_none().then(|| {
                                    icon_btn_state(
                                        Icon::Details,
                                        "会话详情",
                                        move || info.get(),
                                        move || b.dispatch(Cmd::ToggleChatInfo),
                                    )
                                    .test_id("details-open")
                                })),
                        );
                        let picker = picker::Picker::new(b, emoji, picker_mode, picker_width);
                        let conversation = view()
                            .flex_1()
                            .min_w(px(0.))
                            .child(bar)
                            .child(when(
                                move || search_open.get(),
                                move || search::toolbar(b, searching),
                            ))
                            .child(topics::banner(b, id))
                            .child(timeline::timeline(b, id, hidden, selection))
                            .child(dynamic(move || {
                                if selection.get() {
                                    modals::batch_bar(b, selecting)
                                } else {
                                    composer::composer(b, picker)
                                }
                            }));
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .bg(BG)
                            .test_id("room")
                            .on_file_drag_enter(move |_: &nsh_core::element::FileDragEvent| {
                                drag.set(true)
                            })
                            .on_file_drag_leave(move || drag.set(false))
                            .on_file_drop(move |e: &FileDropEvent| {
                                drag.set(false);
                                attachments::dropped(b, e)
                            })
                            .child(when(move || options.wallpaper.get(), wallpaper))
                            .child(picker.layout(conversation, selection))
                            .child(when(
                                move || drag.get(),
                                || {
                                    view()
                                        .absolute()
                                        .top(px(56.))
                                        .bottom(px(8.))
                                        .left(px(8.))
                                        .right(px(8.))
                                        .rounded_2xl()
                                        .border_2()
                                        .border_dashed()
                                        .border_color(BRAND)
                                        .bg(SURFACE_PRIMARY)
                                        .opacity(0.94)
                                        .justify_center()
                                        .items_center()
                                        .gap_1()
                                        .child(heading("松开以发送文件").text_color(ACCENT))
                                        .child(note("支持照片压缩或原文件发送"))
                                },
                            ))
                            .into_element()
                    }
                    None => chrome::welcome(b, options.wallpaper).into_element(),
                }));
            }
            body.child(when(
                move || width.get() == Width::Wide && info.get(),
                move || {
                    view()
                        .w(move || px(columns.get().right))
                        .flex_none()
                        .border_l_1()
                        .border_l_color(DIVIDER)
                        .child(chat_info::details(b, searching, info_media_tab))
                },
            ))
            .child(when(
                move || desktop.is_some() && width.get() != Width::Compact && sidebar_visible.get(),
                move || columns::divider(b, columns, options.sidebar_share),
            ))
            .into_element()
        }))
        .child(when(
            move || chats_open.get(),
            move || {
                nsh_base::sheet()
                    .side(Placement::Left)
                    .backdrop_style(|s| s.bg(nsh_core::color::rgba(0x09170f45)))
                    .default_open(true)
                    .close_on_escape(false)
                    .on_open_change(move |e: &nsh_base::SheetEvent| {
                        if matches!(e, nsh_base::SheetEvent::OpenChange(false, _)) {
                            close_chats();
                        }
                    })
                    .child(
                        chat_list::sidebar(b, in_chat, searching, Some(docked))
                            .test_id("chat-drawer")
                            .w(|| px(336_f32.min(columns::available() - 52.)))
                            .h_full()
                            .border_r_1()
                            .border_r_color(DIVIDER),
                    )
            },
        ))
        .child(when(
            move || drawer.get(),
            move || {
                nsh_base::sheet()
                    .side(Placement::Right)
                    .default_open(true)
                    .close_on_escape(false)
                    .on_open_change(move |e: &nsh_base::SheetEvent| {
                        if matches!(e, nsh_base::SheetEvent::OpenChange(false, _))
                            && info.get_untracked()
                        {
                            b.dispatch(Cmd::ToggleChatInfo)
                        }
                    })
                    .child(
                        view()
                            .w(px(340.))
                            .max_w(percentage(1.))
                            .h_full()
                            .bg(PANEL)
                            .border_l_1()
                            .border_l_color(DIVIDER)
                            .child(chat_info::details(b, searching, info_media_tab)),
                    )
            },
        ))
        .child(when(move || reacting.get(), move || modals::reactions(b)))
        .child(dynamic(move || {
            let open = layer.get()?;
            Some(match open {
                Layer::Proxy if b.read(D::default(), |s| s.show_settings) => {
                    settings::dialog(b, options, settings).into_element()
                }
                Layer::Proxy | Layer::Stickers => return None,
                Layer::QuickSwitcher if sidebar_visible.get() || chats_open.get() => return None,
                Layer::ActionMenu if desktop.is_some() || width.get() != Width::Compact => {
                    message_menu::desktop(b, menu_point).into_element()
                }
                Layer::ActionMenu => nsh_base::sheet()
                    .side(Placement::Bottom)
                    .default_open(true)
                    .detents(vec![
                        nsh_base::SheetDetent::Medium,
                        nsh_base::SheetDetent::Large,
                    ])
                    .grabber(true)
                    .on_open_change(move |e: &nsh_base::SheetEvent| {
                        if matches!(e, nsh_base::SheetEvent::OpenChange(false, _)) {
                            overlays::dismiss(b, open)
                        }
                    })
                    .child(
                        view()
                            .bg(PANEL)
                            .h(px(window().height.0 * 0.55))
                            .p_2()
                            .child(message_menu::menu(b)),
                    )
                    .into_element(),
                Layer::Preview => media_viewer::viewer(b).into_element(),
                Layer::Settings => settings::dialog(b, options, settings).into_element(),
                _ => overlays::dialog(b, open, in_chat).into_element(),
            })
        }))
        .into_element()
}
