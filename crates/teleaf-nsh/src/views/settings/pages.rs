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
                .child(dynamic(move || {
                    let lang = b.read(D::SETTINGS, |s| s.language);
                    heading(page.title(lang)).text_size(px(21.))
                })),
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
            }))
            .child(dynamic(move || {
                let current_lang = b.read(D::SETTINGS, |s| s.language);
                row()
                    .px_4()
                    .min_h(px(48.))
                    .gap_2()
                    .child(text(teleaf_core::i18n::tr(current_lang, "language")).flex_1())
                    .child(
                        chip(
                            "简体中文",
                            current_lang == teleaf_core::i18n::Lang::ZhCn,
                            move || b.dispatch(Cmd::SetLanguage(teleaf_core::i18n::Lang::ZhCn)),
                        )
                        .test_id("lang-zh"),
                    )
                    .child(
                        chip(
                            "English",
                            current_lang == teleaf_core::i18n::Lang::En,
                            move || b.dispatch(Cmd::SetLanguage(teleaf_core::i18n::Lang::En)),
                        )
                        .test_id("lang-en"),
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
    let confirm_terminate_all = signal(false);
    let old_2fa = signal(String::new());
    let new_2fa = signal(String::new());
    let hint_2fa = signal(String::new());
    let cur_passcode = signal(String::new());
    let new_passcode = signal(String::new());
    view()
        .gap_4()
        .child(dynamic(move || {
            let (enabled, hidden, demo, status) = b.read(D::SETTINGS, |s| {
                (
                    s.notifications.enabled,
                    s.notifications.hide_body,
                    s.demo,
                    s.diagnostics.last_notification_status.clone(),
                )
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
                                if !enabled && !demo && !cfg!(target_os = "windows") {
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
                        ))
                        .child(dynamic(move || {
                            let use_secret = b.read(D::SETTINGS, |s| s.use_secret_chats);
                            switch(
                                "启用端到端秘密聊天（重连生效）",
                                "secret-chats-switch",
                                use_secret,
                                move || b.dispatch(Cmd::SetUseSecretChats(!use_secret)),
                            )
                        }))
                        .child(
                            link(Icon::Bell, "发送测试通知", move || {
                                b.send_test_notification()
                            })
                            .test_id("test-notification-btn"),
                        )
                        .child(status.map(|res| {
                            let (msg, color) = match res {
                                Ok(msg) => (msg, ACCENT),
                                Err(err) => (err, DANGER),
                            };
                            view().px_4().pb_3().child(
                                note(msg)
                                    .text_color(color)
                                    .test_id("notification-status"),
                            )
                        })),
                ))
                .child(note(
                    "隐藏正文后，新通知只显示会话名称和消息数量。已单独关闭预览的会话始终隐藏正文。",
                ))
        }))
        .child(dynamic(move || {
            let current = b.read(D::SETTINGS, |s| s.target_translate_lang().to_owned());
            group(
                "消息内联翻译目标语言",
                row()
                    .p_3()
                    .gap_1()
                    .flex_wrap()
                    .children([("zh-CN", "中文"), ("en", "English"), ("ja", "日本語"), ("ko", "한국어")].map(
                        |(code, label)| {
                            chip(label, current == code, move || {
                                b.dispatch(Cmd::SetTranslateLang(code.into()))
                            })
                            .test_id(&format!("translate-lang-{code}"))
                        },
                    )),
            )
        }))
        .child(dynamic(move || {
            use teleaf_core::security::PrivacyLevel;
            let rules = b.read(D::SETTINGS, |s| s.security.privacy_rules);
            group(
                "隐私可见性规则",
                view().p_3().gap_2().test_id("privacy-rules").children(
                    rules.into_iter().map(|(kind, current)| {
                        view()
                            .gap_1()
                            .child(note(kind.label()).font_weight(FontWeight::MEDIUM))
                            .child(row().gap_1().children(
                                [
                                    PrivacyLevel::Everybody,
                                    PrivacyLevel::Contacts,
                                    PrivacyLevel::Nobody,
                                ]
                                .map(|lvl| {
                                    chip(lvl.label(), current == lvl, move || {
                                        b.dispatch(Cmd::SetPrivacyRule { kind, level: lvl })
                                    })
                                    .flex_1()
                                    .test_id(&format!("privacy-{}-{lvl:?}", kind.tag()))
                                }),
                            ))
                    }),
                ),
            )
        }))
        .child(dynamic(move || {
            let (sessions, loading) = b.read(D::SETTINGS, |s| {
                (s.security.sessions.clone(), s.security.sessions_loading)
            });
            let mut body = view().p_3().gap_2().test_id("active-sessions");
            if loading && sessions.is_empty() {
                body = body.child(note("正在读取活跃设备…"));
            } else if sessions.is_empty() {
                body = body.child(note("暂无其他活跃设备记录"));
            } else {
                for sess in &sessions {
                    let sid = sess.id;
                    let is_cur = sess.is_current;
                    body = body.child(
                        row()
                            .p_2()
                            .rounded_xl()
                            .bg(FIELD)
                            .gap_2()
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .child(
                                        text(format!(
                                            "{} · {}{}",
                                            sess.application_name,
                                            sess.device_model,
                                            if is_cur { "（当前设备）" } else { "" }
                                        ))
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate(),
                                    )
                                    .child(
                                        note(format!(
                                            "{} · {}",
                                            sess.platform,
                                            if sess.country.is_empty() {
                                                &sess.ip_address
                                            } else {
                                                &sess.country
                                            }
                                        ))
                                        .truncate(),
                                    ),
                            )
                            .child((!is_cur).then(|| {
                                btn_danger("下线", move || b.dispatch(Cmd::TerminateSession(sid)))
                            })),
                    );
                }
            }
            if sessions.iter().any(|s| !s.is_current) {
                body = body.child(dynamic(move || {
                    if confirm_terminate_all.get() {
                        row()
                            .justify_end()
                            .gap_1()
                            .child(button("取消", move || confirm_terminate_all.set(false)))
                            .child(btn_danger("确认全部下线", move || {
                                confirm_terminate_all.set(false);
                                b.dispatch(Cmd::TerminateAllOtherSessions);
                            }))
                    } else {
                        btn_danger("终止所有其他设备会话", move || {
                            confirm_terminate_all.set(true)
                        })
                        .self_start()
                    }
                }));
            }
            group("活跃设备", body)
        }))
        .child(dynamic(move || {
            let blocked = b.read(D::SETTINGS, |s| {
                s.security
                    .blocked_users
                    .iter()
                    .map(|&uid| {
                        let name = s
                            .store
                            .sender_name(teleaf_core::store::Sender::User(uid))
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("用户 {uid}"));
                        (uid, name)
                    })
                    .collect::<Vec<_>>()
            });
            let content = if blocked.is_empty() {
                view().p_3().child(note("黑名单为空"))
            } else {
                view().p_3().gap_1().children(blocked.into_iter().map(|(uid, name)| {
                    row()
                        .p_2()
                        .rounded_lg()
                        .bg(FIELD)
                        .child(text(name).flex_1().truncate())
                        .child(button("解除屏蔽", move || {
                            b.dispatch(Cmd::BlockUser {
                                user_id: uid,
                                block: false,
                            })
                        }))
                }))
            };
            group("黑名单管理", content)
        }))
        .child(dynamic(move || {
            let pwd = b.read(D::SETTINGS, |s| s.security.password.clone());
            group(
                "两步验证（2FA 云密码）",
                view()
                    .p_3()
                    .gap_2()
                    .test_id("two-fa-section")
                    .child(note(if pwd.has_password {
                        format!("已开启两步验证（提示：{}）", pwd.password_hint)
                    } else {
                        "尚未设置云端两步验证密码".into()
                    }))
                    .child(pwd.has_password.then(|| {
                        field("当前云密码")
                            .masked(true)
                            .max_length(64)
                            .value(move || old_2fa.get())
                            .on_change(move |v: &str| old_2fa.set(v.to_owned()))
                    }))
                    .child(
                        field("新云密码（留空可关闭）")
                            .masked(true)
                            .max_length(64)
                            .value(move || new_2fa.get())
                            .on_change(move |v: &str| new_2fa.set(v.to_owned())),
                    )
                    .child(
                        field("密码提示（选填）")
                            .max_length(64)
                            .value(move || hint_2fa.get())
                            .on_change(move |v: &str| hint_2fa.set(v.to_owned())),
                    )
                    .child(
                        row().justify_end().child(btn_primary("更新云密码", move || {
                            b.dispatch(Cmd::SetCloudPassword {
                                old_password: old_2fa.get_untracked(),
                                new_password: new_2fa.get_untracked(),
                                hint: hint_2fa.get_untracked(),
                            });
                            old_2fa.set(String::new());
                            new_2fa.set(String::new());
                        })),
                    ),
            )
        }))
        .child(dynamic(move || {
            let has_lock = b.read(D::SETTINGS | D::AUTH, |s| s.security.has_passcode());
            group(
                "本地密码锁",
                view()
                    .p_3()
                    .gap_2()
                    .test_id("local-passcode-section")
                    .child(note(if has_lock {
                        "已启用本地 PBKDF2 密码锁（密码仅本地哈希校验，绝不上传或写入日志）"
                    } else {
                        "设置客户端启动及手动锁定密码（4–64 位）"
                    }))
                    .child(has_lock.then(|| {
                        field("当前锁屏密码")
                            .masked(true)
                            .max_length(64)
                            .test_id("passcode-current")
                            .value(move || cur_passcode.get())
                            .on_change(move |v: &str| cur_passcode.set(v.to_owned()))
                    }))
                    .child(
                        field(if has_lock {
                            "新密码（留空表示关闭密码锁）"
                        } else {
                            "设置本地锁屏密码（4–64 位）"
                        })
                        .masked(true)
                        .max_length(64)
                        .test_id("passcode-new")
                        .value(move || new_passcode.get())
                        .on_change(move |v: &str| new_passcode.set(v.to_owned())),
                    )
                    .child(
                        row()
                            .justify_end()
                            .gap_2()
                            .child(has_lock.then(|| {
                                button("立即锁定", move || b.dispatch(Cmd::LockApp))
                                    .test_id("lock-app-btn")
                            }))
                            .child(
                                btn_primary("保存密码锁", move || {
                                    b.dispatch(Cmd::SetLocalPasscode {
                                        current: cur_passcode.get_untracked(),
                                        new_passcode: new_passcode.get_untracked(),
                                    });
                                    cur_passcode.set(String::new());
                                    new_passcode.set(String::new());
                                })
                                .test_id("passcode-save-btn"),
                            ),
                    ),
            )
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

fn profile_card(b: Bridge) -> View {
    let (f0, l0, u0, b0) = b.read(D::default(), |s| {
        (
            s.store.me_first_name.clone(),
            s.store.me_last_name.clone(),
            s.store.me_username.clone(),
            s.store.me_bio.clone(),
        )
    });
    let first = signal(f0);
    let last = signal(l0);
    let username = signal(u0);
    let bio = signal(b0);
    effect(move || {
        let (f, l, u, bi) = b.read(D::SETTINGS, |s| {
            (
                s.store.me_first_name.clone(),
                s.store.me_last_name.clone(),
                s.store.me_username.clone(),
                s.store.me_bio.clone(),
            )
        });
        if first.get_untracked().is_empty() && !f.is_empty() {
            first.set(f);
            last.set(l);
        }
        if username.get_untracked().is_empty() && !u.is_empty() {
            username.set(u);
        }
        if bio.get_untracked().is_empty() && !bi.is_empty() {
            bio.set(bi);
        }
    });
    group(
        "个人资料",
        view()
            .p_4()
            .gap_2()
            .test_id("profile-editor")
            .child(dynamic(move || {
                b.read(D::SETTINGS | D::AVATARS, |s| {
                    let uid = s.store.me_user_id.unwrap_or(0);
                    let display = if s.store.me_first_name.is_empty() {
                        "我".into()
                    } else {
                        format!("{} {}", s.store.me_first_name, s.store.me_last_name)
                            .trim()
                            .to_owned()
                    };
                    let has_photo = s.social.me_photo_id.is_some();
                    row()
                        .gap_3()
                        .items_center()
                        .child(avatar::face(
                            b,
                            uid,
                            &display,
                            s.store.me_avatar.as_ref().map(|a| a.file_id),
                            54.,
                        ))
                        .child(
                            view()
                                .flex_1()
                                .gap_1()
                                .child(heading(display).text_size(px(15.)))
                                .child(
                                    row()
                                        .gap_1()
                                        .child(button("上传头像", move || {
                                            b.spawn(async move {
                                                if let Ok(Some(paths)) = pick_paths(
                                                    nsh_core::file_dialog::OpenDialog::files(),
                                                )
                                                .await
                                                    && let Some(path) = paths.into_iter().next()
                                                {
                                                    b.dispatch(Cmd::SetProfilePhoto(path));
                                                }
                                            });
                                        }))
                                        .child(has_photo.then(|| {
                                            btn_danger("删除头像", move || {
                                                b.dispatch(Cmd::DeleteProfilePhoto)
                                            })
                                        })),
                                ),
                        )
                })
            }))
            .child(
                row()
                    .gap_2()
                    .child(
                        field("名字")
                            .flex_1()
                            .max_length(64)
                            .test_id("profile-first-name")
                            .value(move || first.get())
                            .on_change(move |v: &str| first.set(v.to_owned())),
                    )
                    .child(
                        field("姓氏")
                            .flex_1()
                            .max_length(64)
                            .test_id("profile-last-name")
                            .value(move || last.get())
                            .on_change(move |v: &str| last.set(v.to_owned())),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        field("用户名（不含 @）")
                            .flex_1()
                            .max_length(32)
                            .test_id("profile-username")
                            .value(move || username.get())
                            .on_change(move |v: &str| username.set(v.to_owned())),
                    )
                    .child(
                        button("保存用户名", move || {
                            b.dispatch(Cmd::UpdateProfileUsername(username.get_untracked()))
                        })
                        .test_id("profile-save-username"),
                    ),
            )
            .child(
                field("个人简介")
                    .max_length(140)
                    .test_id("profile-bio")
                    .value(move || bio.get())
                    .on_change(move |v: &str| bio.set(v.to_owned())),
            )
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("保存简介", move || {
                            b.dispatch(Cmd::UpdateProfileBio(bio.get_untracked()))
                        })
                        .test_id("profile-save-bio"),
                    )
                    .child(
                        btn_primary("保存昵称", move || {
                            b.dispatch(Cmd::UpdateProfileName {
                                first_name: first.get_untracked(),
                                last_name: last.get_untracked(),
                            })
                        })
                        .test_id("profile-save-name"),
                    ),
            ),
    )
}

fn accounts_card(b: Bridge) -> View {
    let new_label = signal(String::new());
    group(
        "多账号管理（低内存单实例切换，最多 4 个）",
        view()
            .p_3()
            .gap_2()
            .test_id("multi-account-card")
            .child(dynamic(move || {
                let (slots, active) = b.read(D::SETTINGS, |s| {
                    (s.accounts.slots.clone(), s.accounts.active_session.clone())
                });
                view().gap_1().children(slots.into_iter().map(|slot| {
                    let is_active = slot.session_id == active;
                    let sid = slot.session_id.clone();
                    let sid_rm = slot.session_id.clone();
                    row()
                        .p_2()
                        .rounded_xl()
                        .bg(if is_active { ACTIVE } else { FIELD })
                        .gap_2()
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    text(format!(
                                        "{}{}",
                                        slot.label,
                                        if is_active { " · 当前活跃" } else { "" }
                                    ))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate(),
                                )
                                .child(
                                    (!slot.username.is_empty())
                                        .then(|| note(format!("@{}", slot.username))),
                                ),
                        )
                        .child((!is_active).then(|| {
                            button("切换", move || {
                                b.dispatch(Cmd::SwitchAccount(sid.clone()))
                            })
                        }))
                        .child((!is_active).then(|| {
                            btn_danger("移除", move || {
                                b.dispatch(Cmd::RemoveAccount(sid_rm.clone()))
                            })
                        }))
                }))
            }))
            .child(
                row()
                    .gap_2()
                    .child(
                        field("新账号备注（如：工作号）")
                            .flex_1()
                            .max_length(32)
                            .test_id("add-account-input")
                            .value(move || new_label.get())
                            .on_change(move |v: &str| new_label.set(v.to_owned())),
                    )
                    .child(
                        btn_primary("+ 添加账号", move || {
                            b.dispatch(Cmd::AddAccount(new_label.get_untracked()));
                            new_label.set(String::new());
                        })
                        .test_id("add-account-btn"),
                    ),
            ),
    )
}

fn account(b: Bridge) -> View {
    let demo = b.read(D::default(), |s| s.demo);
    if demo {
        return view()
            .child(profile_card(b))
            .child(accounts_card(b))
            .child(group(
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
        .child(profile_card(b))
        .child(accounts_card(b))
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
            "更新与本地诊断",
            view()
                .p_3()
                .gap_2()
                .child(dynamic(move || {
                    let (status, last_report) = b.read(D::SETTINGS, |s| {
                        (
                            s.diagnostics.update_status.clone(),
                            s.diagnostics.last_exported_report.clone(),
                        )
                    });
                    let mut box_v = view()
                        .gap_2()
                        .child(note(status.label()).test_id("update-status"));
                    if let teleaf_core::diagnostics::UpdateStatus::Available { url, .. } = &status {
                        let url = url.clone();
                        box_v = box_v.child(
                            btn_primary("前往下载新版", move || {
                                b.dispatch(Cmd::OpenUrl(url.clone()))
                            })
                            .self_start()
                            .test_id("open-update-url"),
                        );
                    }
                    if let Some(path) = last_report {
                        box_v = box_v
                            .child(note(format!("最近导出：{path}")).test_id("crash-export-path"));
                    }
                    box_v
                }))
                .child(dynamic(move || {
                    let lang = b.read(D::SETTINGS, |s| s.language);
                    row()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            button(teleaf_core::i18n::tr(lang, "check_updates"), move || {
                                b.check_for_updates()
                            })
                            .test_id("check-updates-btn"),
                        )
                        .child(
                            button(
                                teleaf_core::i18n::tr(lang, "export_crash_report"),
                                move || b.dispatch(Cmd::ExportCrashReport(None)),
                            )
                            .test_id("export-crash-btn"),
                        )
                }))
                .child(note(
                    "崩溃报告仅保存在本机并自动剔除路径、手机号与令牌，除非您手动导出，绝不上传任何遥测数据。",
                )),
        ))
        .child(group(
            "应用信息",
            view().child(setting("TDLib", library)).child(link(
                Icon::External,
                "GitHub 项目主页",
                move || b.dispatch(Cmd::OpenUrl("https://github.com/YoisakiKnd/teleaf".into())),
            )),
        ))
}
