use super::*;
use teleaf_core::proxy::ProxyKind;

pub fn panel(b: Bridge) -> View {
    let kind = computed(move || b.read(D::OVERLAY, |s| s.proxy.form.as_ref().map(|f| f.kind)));
    view()
        .flex_1()
        .gap_2()
        .test_id("proxies")
        .child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                s.proxy.status.as_ref().map(|msg| {
                    note(msg).text_color(if s.proxy.status_error { DANGER } else { MUTED })
                })
            })
        }))
        .child(scroll().flex_1().child(dynamic(move || {
            match kind.get() {
                Some(k) => form(b, k),
                None => view()
                    .gap_3()
                    .child(
                        row()
                            .flex_wrap()
                            .child(btn_primary("添加代理", move || b.action(Action::ProxyAdd)))
                            .child(action(b, "导入环境变量", Action::ProxyImportEnv).bg(PANEL))
                            .child(action(b, "全部停用", Action::ProxyDisableAll).bg(PANEL)),
                    )
                    .child(dynamic(move || {
                        teleaf_core::proxy::detect_env_proxy().map(|(var, parsed)| {
                            note(format!(
                                "检测到系统环境变量 {var}：{} {}:{}（可点击“导入环境变量”一键启用）",
                                parsed.kind.label(),
                                parsed.server,
                                parsed.port
                            ))
                            .text_color(ACCENT)
                        })
                    }))
                    .child(dynamic(move || {
                        b.read(D::OVERLAY | D::SETTINGS, |s| {
                            if s.proxy.entries.is_empty() {
                                return view()
                                    .p_4()
                                    .rounded_xl()
                                    .bg(FIELD)
                                    .items_center()
                                    .gap_1()
                                    .child(heading("当前使用直连").text_size(px(14.5)))
                                    .child(note(if s.proxy.loading {
                                        "正在读取 TDLib 代理配置…"
                                    } else {
                                        "支持添加 SOCKS5 / HTTP / MTProto 代理，或设置 TG_PROXY 启动"
                                    }));
                            }
                            view().gap_2().children(s.proxy.entries.iter().map(|p| {
                                let id = p.id;
                                let ping = if p.pinging {
                                    "测速中…".into()
                                } else if let Some(ms) = p.ping_ms {
                                    format!("{ms} ms")
                                } else {
                                    p.ping_error.clone().unwrap_or_default()
                                };
                                let control = |label: &str, action| {
                                    button(label, move || {
                                        b.dispatch(Cmd::ProxyAction { id, action })
                                    })
                                    .test_id(&format!("{action:?}-{id}"))
                                };
                                view()
                                    .gap_1()
                                    .p_3()
                                    .rounded_lg()
                                    .bg(PANEL)
                                    .test_id(&format!("proxy-{id}"))
                                    .child(heading(format!(
                                        "{} {}:{}",
                                        p.kind.label(),
                                        p.server,
                                        p.port
                                    )))
                                    .child(note({
                                        let status = if p.enabled { "已启用" } else { "未启用" };
                                        if ping.is_empty() {status.to_owned()} else {format!("{status} · {ping}")}
                                    }).text_color(if p.enabled {ACCENT} else {MUTED}))
                                    .child(
                                        row()
                                            .flex_wrap()
                                            .child(control(
                                                if p.enabled { "停用" } else { "启用" },
                                                Action::ProxyToggle,
                                            ))
                                            .child(control("测速", Action::ProxyPing))
                                            .child(control("删除", Action::ProxyDelete)),
                                    )
                            }))
                        })
                    }))
                    .child(dynamic(move || {
                        let back_label = if b.read(D::OVERLAY, |s| s.show_settings) {
                            "返回设置"
                        } else {
                            "关闭"
                        };
                        action(b, back_label, Action::Cancel).test_id("back-proxy")
                    })),
            }
        })))
}
fn form(b: Bridge, kind: ProxyKind) -> View {
    let secret = kind == ProxyKind::Mtproto;
    let mut form = view()
        .p_3()
        .rounded_xl()
        .bg(PANEL)
        .gap_2()
        .test_id("proxy-form")
        .child(row().flex_wrap().children(
            [ProxyKind::Socks5, ProxyKind::Http, ProxyKind::Mtproto].map(|k| {
                chip(k.label(), k == kind, move || {
                    if k != kind {
                        // MTProto reuses the username slot for a secret. Never
                        // show it in an unmasked field after changing type.
                        if secret || k == ProxyKind::Mtproto {
                            b.dispatch(Cmd::SetProxyField {
                                index: 3,
                                value: String::new(),
                            });
                            b.dispatch(Cmd::SetProxyField {
                                index: 4,
                                value: String::new(),
                            });
                        }
                        b.action(if k == kind.next() {
                            Action::ProxyKindNext
                        } else {
                            Action::ProxyKindPrev
                        });
                    }
                })
            }),
        ));
    for (i, name) in [
        "服务器",
        "端口",
        if secret { "Secret" } else { "用户名" },
        "密码",
    ]
    .into_iter()
    .enumerate()
    {
        if secret && i == 3 {
            break;
        }
        form = form.child(note(name)).child(
            field(name)
                .test_id(&format!("proxy-field-{i}"))
                .masked(i == 3 || (i == 2 && secret))
                .auto_correct(false)
                .auto_focus(i == 0)
                .max_length(if i == 1 { 5 } else { 128 })
                .value(move || {
                    b.read(D::OVERLAY, |s| {
                        s.proxy
                            .form
                            .as_ref()
                            .map(|f| match i {
                                0 => f.server.clone(),
                                1 => f.port.clone(),
                                2 => f.user_or_secret.clone(),
                                _ => f.password.clone(),
                            })
                            .unwrap_or_default()
                    })
                })
                .on_change(move |v: &str| {
                    b.dispatch(Cmd::SetProxyField {
                        index: i + 1,
                        value: v.into(),
                    })
                })
                .on_submit(move |_: &str| b.action(Action::ProxySubmit)),
        );
    }
    form.child(dynamic(move || {
        b.read(D::OVERLAY, |s| {
            s.proxy
                .form
                .as_ref()?
                .error
                .as_ref()
                .map(|e| note(e).text_color(DANGER))
        })
    }))
    .child(
        row()
            .child(action(b, "取消", Action::ProxyCancelForm))
            .child(btn_primary("保存并启用", move || {
                b.action(Action::ProxySubmit)
            })),
    )
}
