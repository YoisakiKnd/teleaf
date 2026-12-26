use super::*;
use nsh_core::element::ImageSrc;

pub fn login(b: Bridge) -> AnyElement {
    // Change the native inputs only when the prompt changes. Rebuilding one
    // on every field delta loses selection and marked IME text.
    let prompt = computed(move || {
        b.read(D::AUTH, |s| {
            let a = &s.auth;
            (
                a.setup
                    .as_ref()
                    .map(|form| (form.recovering, form.new_login)),
                a.input_label(),
                a.is_password()
                    || matches!(
                        a.state.as_str(),
                        "authorizationStateWaitCode" | "authorizationStateWaitEmailCode"
                    ),
                a.can_go_back(),
                a.request_qr().is_some(),
            )
        })
    });
    view()
        .flex_1()
        .bg(BG)
        .child(header_bar(
            view()
                .child(heading("Teleaf").text_color(ACCENT).flex_1().min_w(px(0.)).truncate())
                .child(when(|| chrome::title_width() >= 360., move || dynamic(move || {
                    b.read(D::OVERLAY | D::SETTINGS, |s| {
                        s.proxy.active_summary().map(|summary| {
                            row()
                                .px_2()
                                .py_1()
                                .rounded_full()
                                .bg(ACTIVE)
                                .gap_1()
                                .child(icon_sized(Icon::Proxy, 14., ACCENT))
                                .min_w(px(0.))
                                .child(note(summary).text_color(ACCENT).truncate())
                        })
                    })
                })))
                .child(
                    button("代理设置", move || b.dispatch(Cmd::OpenProxySettings))
                        .test_id("proxy-open"),
                )
                .child(use_context::<DesktopWindow>().and_then(|d| d.pin).map(window_pin)),
        ))
        .child(
            scroll().flex_1().child(
                view()
                    .my_6()
                    .p_6()
                    .gap_3()
                    .w_full()
                    .max_w(px(420.))
                    .bg(PANEL)
                    .border_1()
                    .border_color(DIVIDER)
                    .shadow_sm()
                    .rounded_2xl()
                    .self_center()
                    .test_id("auth")
                    .child(
                        text(move || b.read(D::AUTH, |s| s.auth.title()))
                            .text_size(px(21.))
                            .font_weight(FontWeight::BOLD),
                    )
                    .child(
                        text(move || b.read(D::AUTH, |s| {
                            if s.auth.confirmation_link.is_some() {
                                "使用已登录 Telegram 的设备扫描二维码，或复制登录链接。".into()
                            } else {
                                s.auth.detail.clone()
                            }
                        }))
                            .text_size(px(13.5))
                            .text_color(MUTED),
                    )
                    .child(dynamic(move || {
                        let (setup, label, masked, back, qr) = prompt.get();
                        let mut form = view().gap_2();
                        if let Some((recovering, new)) = setup {
                            if new {
                                let warning = "继续将创建新登录，旧数据库不会用于本次登录。要输入原密钥，请返回。";
                                form = form.child(note(warning).text_color(DANGER));
                            }
                            for (i, name) in ["API ID", "API Hash", "数据库恢复密钥"]
                                .into_iter()
                                .enumerate()
                            {
                                if (i == 2) != recovering || new {
                                    continue;
                                }
                                form = form.child(note(name)).child(
                                    field(name)
                                        .test_id(&format!("setup-{i}"))
                                        .max_length(4096)
                                        .masked(i != 0)
                                        .auto_fill(nsh_core::AutoFill::Off)
                                        .auto_capitalize(AutoCapitalize::None)
                                        .auto_correct(false)
                                        .auto_focus(if recovering { i == 2 } else { i == 0 })
                                        .value(move || {
                                            b.read(D::AUTH, |s| {
                                                s.auth
                                                    .setup
                                                    .as_ref()
                                                    .map(|f| f.field(i).to_owned())
                                                    .unwrap_or_default()
                                            })
                                        })
                                        .on_change(move |v: &str| {
                                            b.dispatch(Cmd::AuthSetField {
                                                index: i,
                                                value: v.into(),
                                            })
                                        })
                                        .on_submit(move |_: &str| b.dispatch(Cmd::AuthSubmit)),
                                );
                            }
                            if recovering && !new {
                                form = form.child(button("开始新登录", move || {
                                    b.dispatch(Cmd::AuthStartNewLogin)
                                }));
                            }
                        } else if let Some(name) = label {
                            form = form.child(
                                field(name)
                                    .test_id("auth-input")
                                    .max_length(4096)
                                    .masked(masked)
                                    .auto_capitalize(AutoCapitalize::None)
                                    .auto_correct(false)
                                    .auto_focus(true)
                                    .value(move || b.read(D::AUTH, |s| s.auth.input_text().to_owned()))
                                    .on_change(move |v: &str| b.dispatch(Cmd::AuthSetInput(v.into())))
                                    .on_submit(move |_: &str| b.dispatch(Cmd::AuthSubmit)),
                            );
                        }
                        if setup.is_some() || label.is_some() {
                            form = form.child(btn_primary("继续", move || b.dispatch(Cmd::AuthSubmit)));
                        }
                        let mut secondary = row().flex_wrap();
                        if qr {
                            secondary = secondary.child(button("二维码登录", move || {
                                b.dispatch(Cmd::AuthRequestQr)
                            }));
                        }
                        if back {
                            secondary = secondary.child(button("返回", move || b.dispatch(Cmd::AuthBack)));
                        }
                        if setup.is_some() {
                            secondary = secondary.child(action(
                                b,
                                "打开 my.telegram.org",
                                Action::OpenLink,
                            ));
                        } else {
                            secondary = secondary
                                .child(button("API 设置", move || b.dispatch(Cmd::AuthOpenSetup)));
                        }
                        form.child(secondary)
                    }))
                    .child(dynamic(move || {
                        b.read(D::AUTH, |s| s.auth.confirmation_link.as_deref().map(qr_code))
                    }))
                    .child(
                        text(move || {
                            b.read(D::AUTH | D::CONNECTION, |s| {
                                match s.auth.message.as_str() {
                                    "" => s.status.clone(),
                                    "API 配置不正确，按 F3 重新填写。" => "API 配置不正确，请在“API 设置”中重新填写。".into(),
                                    msg => msg.to_owned(),
                                }
                            })
                        })
                        .text_size(px(13.))
                        .text_color(move || {
                            b.read(D::AUTH, |s| if s.auth.is_error { DANGER } else { MUTED })
                        }),
                    ),
            ),
        )
        .into_element()
}

fn qr_code(link: &str) -> View {
    let mut result = view().items_center().gap_2();
    if let Some(rows) = teleaf_core::qr::rows(link) {
        let n = rows[0].chars().count();
        let side = n * 4;
        let mut pixels = vec![255u8; side * side * 4];
        for (r, row) in rows.iter().enumerate() {
            for (x, c) in row.chars().enumerate() {
                for (half, black) in [matches!(c, '█' | '▀'), matches!(c, '█' | '▄')]
                    .into_iter()
                    .enumerate()
                {
                    let y = r * 2 + half;
                    if black && y < n {
                        for dy in 0..4 {
                            for dx in 0..4 {
                                let i = ((y * 4 + dy) * side + x * 4 + dx) * 4;
                                pixels[i..i + 3].fill(0);
                            }
                        }
                    }
                }
            }
        }
        result = result.child(
            view()
                .p_3()
                .rounded_2xl()
                .bg(rgb(0xffffff))
                .border_1()
                .border_color(DIVIDER)
                .child(
                    image(ImageSrc::rgba(side as u32, side as u32, pixels))
                        .w(px(side as f32))
                        .h(px(side as f32))
                        .max_w(percentage(1.)),
                ),
        );
    }
    let copied = signal(false);
    let link_text = link.to_owned();
    result
        .child(note("打开手机 Telegram → 设置 → 设备 → 扫描二维码"))
        .child(row().w_full().justify_center().child(dynamic(move || {
            let link_text = link_text.clone();
            button(
                if copied.get() {
                    "已复制"
                } else {
                    "复制链接"
                },
                move || {
                    drop(set_clipboard_text(link_text.clone()));
                    copied.set(true);
                },
            )
            .test_id("qr-copy-link")
        })))
}
