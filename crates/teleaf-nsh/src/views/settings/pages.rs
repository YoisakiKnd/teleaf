use super::*;
use nsh_core::{AccessibilityState, Checked};

pub(super) fn detail(b: Bridge, opts: Options, page: Page, wide: bool) -> View {
    let mut pane = view().flex_1().min_w(px(0.)).test_id("settings-detail");
    if wide {
        pane = pane.child(
            view()
                .w_full()
                .max_w(px(640.))
                .self_center()
                .px_5()
                .pt_5()
                .child(heading(page.meta().1).text_size(px(21.))),
        );
    }
    let body = match page {
        Page::Network => {
            return pane.child(
                view()
                    .flex_1()
                    .w_full()
                    .max_w(px(640.))
                    .self_center()
                    .p_4()
                    .child(dynamic(move || {
                        b.read(D::SETTINGS | D::OVERLAY | D::CONNECTION, |s| {
                            let summary = s.proxy.active_summary().unwrap_or_else(|| "直连".into());
                            row()
                                .p_3()
                                .mb_3()
                                .rounded_xl()
                                .bg(PANEL)
                                .child(icon(Icon::Proxy, ACCENT))
                                .child(
                                    view()
                                        .flex_1()
                                        .gap_1()
                                        .child(heading(summary).text_size(px(14.)).truncate())
                                        .child(
                                            note(if s.demo {
                                                "离线演示"
                                            } else {
                                                &s.connection_label
                                            })
                                            .truncate(),
                                        ),
                                )
                        })
                    }))
                    .child(proxy::panel(b)),
            );
        }
        Page::Shortcuts => {
            return pane.child(
                view()
                    .flex_1()
                    .bg(PANEL)
                    .rounded_2xl()
                    .m_4()
                    .p_3()
                    .child(overlays::shortcuts()),
            );
        }
        Page::Appearance => appearance(b, opts),
        Page::Notifications => notifications(b),
        Page::Storage => storage(b),
        Page::Account => account(b),
        Page::About => about(b),
    };
    pane.child(
        scroll().flex_1().child(
            body.w_full()
                .max_w(px(640.))
                .self_center()
                .p_4()
                .pb_6()
                .gap_4(),
        ),
    )
}

fn group(title: &'static str, contents: impl IntoElement) -> View {
    view()
        .gap_2()
        .child(
            note(title)
                .text_color(ACCENT)
                .font_weight(FontWeight::SEMIBOLD)
                .ml_2(),
        )
        .child(
            view()
                .bg(PANEL)
                .rounded_2xl()
                .overflow_hidden()
                .child(contents),
        )
}

fn setting(label: &'static str, value: impl Into<String>) -> View {
    view()
        .px_4()
        .py_3()
        .gap_1()
        .child(text(label).font_weight(FontWeight::MEDIUM))
        .child(note(value))
}

fn link(glyph: Icon, label: &'static str, action: impl Fn() + 'static) -> View {
    row()
        .px_4()
        .min_h(px(48.))
        .gap_3()
        .label(label)
        .role(AccessibilityRole::Button)
        .on_press(action)
        .hover(|s| s.bg(SURFACE_HOVER))
        .active(|s| s.bg(ACTIVE))
        .child(icon_sized(glyph, 18., ACCENT))
        .child(text(label).flex_1().text_color(INK))
        .child(icon_sized(Icon::ChevronRight, 15., MUTED))
}

fn switch(label: &'static str, id: &'static str, value: bool, f: impl Fn() + 'static) -> View {
    toggle_switch(label, value, f)
        .bg(PANEL)
        .px_4()
        .min_h(px(48.))
        .test_id(id)
}

fn message_size(b: Bridge, scale: MessageScale) -> View {
    let percent = scale.0;
    let change = move |next: u8| {
        percent.set(next);
        save(
            b,
            Preferences {
                message_scale: Some(next),
                ..Default::default()
            },
        );
    };
    row()
        .min_h(px(48.))
        .px_4()
        .child(text("消息字号").flex_1())
        .child(
            icon_btn(Icon::Minus, "缩小字号", move || {
                change((percent.get_untracked() - 10).max(90))
            })
            .test_id("text-smaller")
            .disabled(move || percent.get() <= 90)
            .disabled_style(|s| s.opacity(0.35)),
        )
        .child(
            view()
                .w(px(60.))
                .h(px(40.))
                .items_center()
                .justify_center()
                .rounded_lg()
                .bg(FIELD)
                .role(AccessibilityRole::Button)
                .label("恢复默认字号")
                .hover(|s| s.bg(SURFACE_HOVER))
                .on_press(move || change(100))
                .test_id("text-reset")
                .child(
                    text(move || format!("{}%", percent.get()))
                        .text_color(ACCENT)
                        .text_size(px(13.)),
                ),
        )
        .child(
            icon_btn(Icon::Plus, "放大字号", move || {
                change((percent.get_untracked() + 10).min(130))
            })
            .test_id("text-larger")
            .disabled(move || percent.get() >= 130)
            .disabled_style(|s| s.opacity(0.35)),
        )
}

fn appearance(b: Bridge, opts: Options) -> View {
    let preview = view()
        .bg(BG)
        .rounded_2xl()
        .overflow_hidden()
        .p_4()
        .gap_2()
        .test_id("theme-preview")
        .child(when(move || opts.wallpaper.get(), wallpaper))
        .child(
            text("周末去喝茶吗？")
                .text_size(move || opts.scale.size())
                .test_id("sample-message")
                .self_start()
                .bg(BUBBLE_IN)
                .text_color(INK)
                .rounded_xl()
                .px_3()
                .py_2(),
        )
        .child(
            row()
                .self_end()
                .bg(BUBBLE_OUT)
                .rounded_xl()
                .px_3()
                .py_2()
                .child(
                    text("好呀，下午见！")
                        .text_size(move || opts.scale.size())
                        .text_color(INK),
                )
                .child(icon_sized(Icon::Read, 15., BUBBLE_OUT_META)),
        );
    let modes = row()
        .p_1()
        .gap_1()
        .role(AccessibilityRole::Radiogroup)
        .label("界面主题")
        .children(
            [
                (Appearance::System, "跟随系统", "system"),
                (Appearance::Light, "浅色", "light"),
                (Appearance::Dark, "深色", "dark"),
            ]
            .map(|(mode, label, key)| {
                let selected = move || opts.theme.get() == mode;
                row()
                    .flex_1()
                    .gap_1()
                    .min_h(px(44.))
                    .rounded_xl()
                    .justify_center()
                    .role(AccessibilityRole::Radio)
                    .accessibility_state(move || AccessibilityState {
                        checked: Some(if selected() {
                            Checked::True
                        } else {
                            Checked::False
                        }),
                        ..Default::default()
                    })
                    .label(label)
                    .test_id(&format!("theme-{key}"))
                    .bg(move || if selected() { ACTIVE } else { PANEL })
                    .hover(|s| s.bg(SURFACE_HOVER))
                    .on_press(move || {
                        opts.theme.set(mode);
                        save(
                            b,
                            Preferences {
                                native_theme: Some(key.into()),
                                ..Default::default()
                            },
                        );
                    })
                    .child(when(selected, || icon_sized(Icon::Check, 15., ACCENT)))
                    .child(
                        text(label)
                            .text_color(move || if selected() { ACCENT } else { MUTED })
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM),
                    )
            }),
        );
    let mut body = view().child(preview).child(group(
        "界面主题",
        view()
            .child(modes)
            .child(message_size(b, opts.scale))
            .child(dynamic(move || {
                switch(
                    "聊天背景图案",
                    "wallpaper-switch",
                    opts.wallpaper.get(),
                    move || {
                        let next = !opts.wallpaper.get_untracked();
                        opts.wallpaper.set(next);
                        save(
                            b,
                            Preferences {
                                chat_wallpaper: Some(next),
                                ..Default::default()
                            },
                        );
                    },
                )
            })),
    ));
    if let Some(desktop) = opts.desktop {
        body = body
            .child(group(
                "桌面窗口",
                view()
                    .child(desktop.pin.map(|pin| {
                        dynamic(move || {
                            switch("窗口始终置顶", "pin-switch", pin.get(), move || {
                                pin.update(|v| *v = !*v)
                            })
                        })
                    }))
                    .child(dynamic(move || {
                        switch(
                            "宽屏自动分栏",
                            "dock-switch",
                            opts.docked.get(),
                            move || opts.docked.update(|v| *v = !*v),
                        )
                    })),
            ))
            .child(note(format!(
                "窗口宽度达到 {} pt 时并排显示会话列表和聊天。拖动分隔线可调整比例。",
                columns::TWO_COLUMNS
            )));
    }
    body
}

fn notifications(b: Bridge) -> View {
    view().child(dynamic(move || {
        let (enabled, hidden, demo) = b.read(D::SETTINGS, |s| {
            (s.notifications.enabled, s.notifications.hide_body, s.demo)
        });
        view()
            .gap_4()
            .child(
                row()
                    .p_4()
                    .rounded_2xl()
                    .bg(PANEL)
                    .gap_3()
                    .child(chrome::mark(42.))
                    .child(
                        view()
                            .flex_1()
                            .gap_1()
                            .child(heading("Teleaf").text_size(px(14.)))
                            .child(note(if !enabled {
                                "消息通知已关闭"
                            } else if hidden {
                                "收到一条新消息"
                            } else {
                                "小林：周末去喝茶吗？"
                            })),
                    )
                    .child(note("预览")),
            )
            .child(group(
                "消息提醒",
                view()
                    .child(switch(
                        "消息通知",
                        "notify-switch",
                        enabled,
                        move || {
                            if !enabled && !demo {
                                drop(request_notification_permission());
                            }
                            b.action(Action::ToggleNotifications);
                        },
                    ))
                    .child(switch(
                        "隐藏消息正文",
                        "privacy-switch",
                        hidden,
                        move || b.dispatch(Cmd::HideNotificationBody(!hidden)),
                    )),
            ))
            .child(note(
                "隐藏正文后，新通知只显示会话名称和消息数量。已单独关闭预览的会话始终隐藏正文。",
            ))
    }))
}

fn storage(b: Bridge) -> View {
    view()
        .child(dynamic(move || {
            b.read(D::SETTINGS | D::OVERLAY, |s| {
                let size = s
                    .parity
                    .storage_size
                    .map(teleaf_core::attachments::display_size)
                    .unwrap_or_else(|| {
                        if s.parity.querying_storage() {
                            "正在查询…"
                        } else {
                            "暂不可用"
                        }
                        .into()
                    });
                let mut card = view().child(
                    row()
                        .p_4()
                        .gap_3()
                        .child(icon_sized(Icon::Folder, 26., ACCENT))
                        .child(
                            heading(format!("缓存 · {size}"))
                                .flex_1()
                                .text_size(px(18.))
                                .truncate(),
                        )
                        .child(
                            icon_btn(Icon::Repeat, "刷新占用", move || {
                                b.dispatch(Cmd::OpenStorageStats)
                            })
                            .disabled(s.parity.cleaning_storage() || s.parity.querying_storage())
                            .disabled_style(|s| s.opacity(0.4))
                            .test_id("refresh-storage"),
                        ),
                );
                if s.parity.cleaning_storage() {
                    card = card.child(note("正在清理媒体缓存…").text_color(ACCENT).px_4().pb_3());
                } else if s.parity.storage_confirmation {
                    card = card.child(
                        view()
                            .px_4()
                            .pb_3()
                            .gap_3()
                            .child(text("清除本机的媒体缓存？云端消息不受影响。"))
                            .child(
                                row()
                                    .justify_end()
                                    .child(action(b, "取消", Action::CancelStorage))
                                    .child(
                                        btn_danger("确认清理", move || {
                                            b.action(Action::ConfirmStorage)
                                        })
                                        .test_id("optimize"),
                                    ),
                            ),
                    );
                } else {
                    card = card.child(link(Icon::Trash, "清理缓存", move || {
                        b.action(Action::CleanStorage)
                    }));
                }
                group("本地存储", card)
            })
        }))
        .child(note("清理后，查看照片和文件时可能需要重新下载。"))
        .child(dynamic(move || {
            let current = b.read(D::SETTINGS, |s| s.parallel_downloads);
            let mut options = row().gap_2().px_3().py_2();
            for n in [1, 3, 6] {
                options = options.child(
                    chip(&format!("{n} 个"), current == n, move || {
                        b.dispatch(Cmd::SetParallelDownloads(n))
                    })
                    .flex_1()
                    .px_1()
                    .test_id(&format!("parallel-downloads-{n}")),
                );
            }
            group("同时下载的文件和视频", options)
        }))
        .child(note(
            "超出数量的任务会排队，离开会话会清除等待项。单个文件的分片由 TDLib 管理。",
        ))
        .child(when(
            || !cfg!(any(target_os = "android", target_os = "ios")),
            move || {
                dynamic(move || {
                    let directory = b.read(D::SETTINGS, |s| s.download_dir.clone());
                    let mut card = view()
                        .child(setting(
                            "另存为时默认打开",
                            directory.as_deref().unwrap_or("系统默认目录"),
                        ))
                        .child(
                            link(Icon::Download, "选择下载目录", move || {
                                b.spawn(async move {
                                    match pick_paths(nsh_core::file_dialog::OpenDialog::folders())
                                        .await
                                    {
                                        Ok(Some(paths)) => {
                                            if let Some(path) = paths.into_iter().next() {
                                                b.dispatch(Cmd::SetDownloadDirectory(path));
                                            }
                                        }
                                        Err(error) => b.error.set(Some(error)),
                                        _ => {}
                                    }
                                });
                            })
                            .test_id("pick-downloads"),
                        );
                    if directory.is_some() {
                        card = card.child(link(Icon::Repeat, "恢复默认目录", move || {
                            b.action(Action::ResetDownloads)
                        }));
                    }
                    group("下载", card)
                })
            },
        ))
}

fn account(b: Bridge) -> View {
    let demo = b.read(D::default(), |s| s.demo);
    if demo {
        return view().child(group(
            "离线演示",
            setting(
                "未连接真实账号",
                "不加 --demo 启动 Teleaf，即可配置 API、登录和管理当前账号。",
            ),
        ));
    }
    let (api_id, directory) = b.read(D::default(), |s| s.auth.config_summary());
    let confirm = signal(None::<&'static str>);
    view()
        .child(group(
            "本机账号",
            view()
                .child(setting("API ID", api_id))
                .child(setting("数据目录", directory))
                .child(link(Icon::Settings, "API 设置", move || {
                    b.dispatch(Cmd::AuthOpenSetup)
                }))
                .child(link(
                    Icon::External,
                    "前往 Telegram 管理 API",
                    move || b.action(Action::OpenLink),
                )),
        ))
        .child(group(
            "登录管理",
            dynamic(move || match confirm.get() {
                Some("logout") => view()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .test_id("confirm-logout")
                    .child(text(
                        "确定要退出当前 Telegram 账号吗？本机登录状态将被清除。",
                    ))
                    .child(
                        row()
                            .justify_end()
                            .child(button("取消", move || confirm.set(None)))
                            .child(
                                btn_danger("确认退出", move || {
                                    confirm.set(None);
                                    b.dispatch(Cmd::ConfirmLogout);
                                })
                                .test_id("confirm-logout-ok"),
                            ),
                    ),
                Some("new_login") => view()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .test_id("confirm-new-login")
                    .child(text("创建新登录将切换当前会话，确定继续？"))
                    .child(
                        row()
                            .justify_end()
                            .child(button("取消", move || confirm.set(None)))
                            .child(
                                btn_danger("继续新登录", move || {
                                    confirm.set(None);
                                    b.dispatch(Cmd::AuthStartNewLogin);
                                })
                                .test_id("confirm-new-login-ok"),
                            ),
                    ),
                _ => view()
                    .child(
                        link(Icon::User, "新登录", move || {
                            confirm.set(Some("new_login"))
                        })
                        .test_id("start-new-login"),
                    )
                    .child(
                        btn_danger("退出登录", move || confirm.set(Some("logout")))
                            .bg(PANEL)
                            .min_h(px(48.))
                            .test_id("logout-btn"),
                    ),
            }),
        ))
}

fn about(b: Bridge) -> View {
    let library = b.read(D::default(), |s| {
        s.tdlib_path.clone().unwrap_or_else(|| "未连接".into())
    });
    view()
        .child(
            view()
                .items_center()
                .gap_2()
                .py_4()
                .child(chrome::mark(64.))
                .child(heading("Teleaf").text_size(px(23.)))
                .child(note(format!("版本 {}  ·  MIT", env!("CARGO_PKG_VERSION")))),
        )
        .child(group(
            "应用信息",
            view().child(setting("TDLib", library)).child(link(
                Icon::External,
                "GitHub 项目主页",
                move || b.dispatch(Cmd::OpenUrl("https://github.com/YoisakiKnd/teleaf".into())),
            )),
        ))
}
