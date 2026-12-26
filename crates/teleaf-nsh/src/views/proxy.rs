use super::*;
use teleaf_core::proxy::{ProxyEntry, ProxyKind};

// These core notices refer to terminal-only keys. The native dialog offers
// explicit controls, and importing only fills out the form.
pub(super) fn status_text(msg: &str) -> &str {
    match msg {
        "TG_PROXY 格式无效，按 F9 修正代理或手动选择直连" => {
            "TG_PROXY 格式无效，请在代理设置中修正代理或选择直连"
        }
        "代理测速超时，按 t 重试" => "代理测速超时，请重新测速",
        "无法读取代理列表，按 F9 重试或切换直连" => {
            "无法读取代理列表，请重新打开代理设置或切换直连"
        }
        "代理设置失败，按 F9 检查地址、端口和凭据，或切换直连" => {
            "代理设置失败，请检查地址、端口和凭据，或切换直连"
        }
        "代理测速失败，按 F9 检查端口或切换直连" => {
            "代理测速失败，请检查端口或切换直连"
        }
        "无法更新 TDLib 网络状态，按 F9 检查代理或切换直连" => {
            "无法更新 TDLib 网络状态，请检查代理或切换直连"
        }
        "连接代理超时，按 F9 检查端口或切换直连" => {
            "连接代理超时，请检查端口或切换直连"
        }
        _ => msg.strip_suffix("，按 Enter 保存并启用").unwrap_or(msg),
    }
}

pub fn panel(b: Bridge) -> View {
    let kind = computed(move || b.read(D::OVERLAY, |s| s.proxy.form.as_ref().map(|f| f.kind)));
    view()
        .flex_1()
        .gap_2()
        .test_id("proxies")
        .child(dynamic(move || {
            b.read(D::OVERLAY | D::SETTINGS, |s| {
                let msg = s.proxy.status.as_deref()?;
                if s.proxy.form.is_none() && msg.starts_with("已从环境变量 ") {
                    return None;
                }
                Some(note(status_text(msg)).text_color(if s.proxy.status_error {
                    DANGER
                } else {
                    MUTED
                }))
            })
        }))
        .child(scroll().flex_1().child(dynamic(move || {
            match kind.get() {
                Some(k) => form(b, k),
                None => {
                    view()
                        .gap_3()
                        .child(
                            row()
                                .flex_wrap()
                                .child(btn_primary("添加代理", move || {
                                    b.action(Action::ProxyAdd)
                                }))
                                .child(action(b, "导入环境变量", Action::ProxyImportEnv).bg(PANEL))
                                .child(action(b, "全部停用", Action::ProxyDisableAll).bg(PANEL)),
                        )
                        .child(teleaf_core::proxy::detect_env_proxy().map(|(var, _)| {
                            note(format!("检测到 {var}，导入后需确认保存才会启用。"))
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
                                        .child(
                                            heading(if s.proxy.loading {
                                                "正在读取代理配置…"
                                            } else {
                                                "暂无代理"
                                            })
                                            .text_size(px(14.5)),
                                        )
                                        .child(note("支持 SOCKS5、HTTP 和 MTProto"));
                                }
                                view()
                                    .gap_2()
                                    .children(s.proxy.entries.iter().map(|p| entry(b, p)))
                            })
                        }))
                        .child(dynamic(move || {
                            let back_label = if b.read(D::OVERLAY, |s| s.show_settings) {
                                "返回设置"
                            } else {
                                "关闭"
                            };
                            action(b, back_label, Action::Cancel).test_id("back-proxy")
                        }))
                }
            }
        })))
}

fn entry(b: Bridge, p: &ProxyEntry) -> View {
    let id = p.id;
    let dispatch = move |action| b.dispatch(Cmd::ProxyAction { id, action });
    let endpoint = if p.server.contains(':') {
        format!("[{}]:{}", p.server, p.port)
    } else {
        format!("{}:{}", p.server, p.port)
    };
    let ping = if p.pinging {
        Some(note("测速中…"))
    } else if let Some(error) = &p.ping_error {
        Some(note(error).text_color(DANGER))
    } else {
        p.ping_ms
            .map(|ms| note(format!("{ms} ms")).text_color(ACCENT))
    };
    view()
        .gap_2()
        .p_3()
        .rounded_xl()
        .bg(PANEL)
        .test_id(&format!("proxy-{id}"))
        .child(
            row()
                .justify_between()
                .child(
                    note(p.kind.label())
                        .text_color(ACCENT)
                        .bg(ACTIVE)
                        .px_2()
                        .py_1()
                        .rounded_lg(),
                )
                .child(ping),
        )
        .child(heading(&endpoint).text_size(px(15.)))
        .child(
            row()
                .flex_wrap()
                .child(
                    toggle_switch(
                        if p.enabled { "已启用" } else { "未启用" },
                        p.enabled,
                        move || dispatch(Action::ProxyToggle),
                    )
                    .label(format!("启用 {} {endpoint}", p.kind.label()))
                    .test_id(&format!("ProxyToggle-{id}")),
                )
                .child(
                    button("测速", move || dispatch(Action::ProxyPing))
                        .disabled(p.pinging)
                        .disabled_style(|s| s.opacity(0.5))
                        .test_id(&format!("ProxyPing-{id}")),
                )
                .child(
                    btn_danger("删除", move || dispatch(Action::ProxyDelete))
                        .test_id(&format!("ProxyDelete-{id}")),
                ),
        )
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
                .masked(i >= 2)
                .auto_fill(nsh_core::AutoFill::Off)
                .auto_capitalize(AutoCapitalize::None)
                .keyboard_type(if i == 1 {
                    KeyboardType::Number
                } else {
                    KeyboardType::Default
                })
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
