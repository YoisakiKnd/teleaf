use super::*;
use teleaf_core::{
    CoreState,
    instant_view::{Kind, State},
    store::LinkItem,
};

pub fn dismiss(b: Bridge, open: Layer) {
    let next = b.read(D::default(), |s| {
        if s.active_overlay() != Some(open) {
            return None;
        }
        Some(match open {
            Layer::Proxy if s.proxy.form.is_some() => Action::ProxyCancelForm,
            Layer::Settings if s.parity.storage_confirmation => Action::CancelStorage,
            Layer::InstantView => Action::CloseInstantView,
            _ => Action::Cancel,
        })
    });
    if let Some(action) = next {
        b.action(action);
    }
}

pub fn sheet(b: Bridge, title: &str, body: View, close: impl Fn() + Copy + 'static) -> Dialog {
    card(b, title, body, None, close)
}
fn card(
    b: Bridge,
    title: &str,
    body: View,
    layer: Option<Layer>,
    close: impl Fn() + Copy + 'static,
) -> Dialog {
    let full = layer == Some(Layer::InstantView);
    let compact = layer == Some(Layer::DeleteConfirm);
    let sending = layer == Some(Layer::Attachments);
    let max_width = if compact {
        420.
    } else if sending {
        464.
    } else {
        560.
    };
    let header = if sending {
        attachments::header(b, close)
    } else {
        row().child(heading(title).flex_1().truncate()).child(
            icon_btn(Icon::Close, "关闭", close)
                .label("关闭")
                .test_id("dismiss"),
        )
    };
    let ime = use_context::<Ime>();
    nsh_base::dialog()
        .animation(ModalAnimation::Fade)
        .presentation(if full {
            ModalPresentation::FullScreen
        } else {
            ModalPresentation::FormSheet
        })
        .close_on_escape(false)
        .on_cancel(move || {
            if !ime.is_some_and(|ime| ime.0.get_untracked()) {
                close();
            }
        })
        .child(
            keyboard_avoiding_view()
                .bg(nsh_core::color::rgba(0x08120f70))
                .justify_center()
                .text_color(INK)
                .text_size(px(15.))
                .child(
                    view()
                        .w_full()
                        .h_full()
                        .max_h(move || {
                            if sending {
                                attachments::height(b)
                            } else {
                                px(if full {
                                    4000.
                                } else if compact {
                                    320.
                                } else {
                                    580.
                                })
                            }
                        })
                        .bg(PANEL)
                        .rounded_xl()
                        .max_w(px(if full { 4000. } else { max_width }))
                        .self_center()
                        .p_3()
                        .gap_3()
                        .child(header)
                        .child(dynamic(move || {
                            b.error
                                .get()
                                .or_else(|| {
                                    b.read(D::NOTICE, |s| {
                                        if s.notice_error {
                                            s.notice.clone()
                                        } else {
                                            None
                                        }
                                    })
                                })
                                .map(|msg| {
                                    note(msg)
                                        .text_color(DANGER)
                                        .on_press(move || b.error.set(None))
                                })
                        }))
                        .child(body),
                ),
        )
}

pub fn dialog(b: Bridge, open: Layer, in_chat: Signal<bool>) -> Dialog {
    let (title, panel) = match open {
        Layer::QuickSwitcher => ("快速切换", quick_switcher::panel(b, in_chat)),
        Layer::Settings => unreachable!("settings owns its dialog"),
        Layer::Attachments => ("发送附件", attachments::panel(b)),
        Layer::Topics => ("论坛话题", topics::panel(b)),
        Layer::Forward => ("转发到", modals::forward(b)),
        Layer::DeleteConfirm => ("删除消息", modals::delete(b)),
        Layer::InstantView => ("即时阅读", reader(b)),
        Layer::Choice => {
            let title = b.read(D::default(), |s| {
                s.choice
                    .as_ref()
                    .map(|c| c.title.clone())
                    .unwrap_or_else(|| "选项".into())
            });
            return card(b, &title, choice(b), Some(open), move || dismiss(b, open));
        }
        Layer::LinkPicker => ("链接与提及", links(b)),
        Layer::InlinePicker => ("Bot 按钮", inline(b)),
        Layer::Help => ("快捷键与使用指南", help(b)),
        Layer::Folders => ("切换会话分组", folders(b)),
        Layer::Proxy | Layer::ActionMenu | Layer::Stickers | Layer::Preview | Layer::ChatInfo => {
            unreachable!("not a native dialog")
        }
    };
    card(b, title, panel, Some(open), move || dismiss(b, open))
}

fn help(_b: Bridge) -> View {
    view().flex_1().gap_2().child(shortcuts())
}

pub(super) fn shortcuts() -> View {
    let section = |title: &'static str, items: &[(&'static str, &'static str)]| {
        view()
            .p_3()
            .gap_2()
            .rounded_xl()
            .bg(FIELD)
            .child(
                row()
                    .gap_1()
                    .child(icon_sized(Icon::Help, 15., ACCENT))
                    .child(
                        text(title)
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ACCENT),
                    ),
            )
            .children(items.iter().map(|(keys, desc)| {
                row()
                    .justify_between()
                    .gap_3()
                    .child(text(*desc).text_size(px(13.)).flex_1())
                    .child(
                        text(*keys)
                            .text_size(px(12.))
                            .font_family("monospace")
                            .px_2()
                            .py(px(2.))
                            .rounded_md()
                            .bg(PANEL)
                            .text_color(INK),
                    )
            }))
    };
    let show_advanced = signal(false);
    view().flex_1().gap_2().test_id("help").child(
        scroll().flex_1().child(
            view()
                .gap_3()
                .child(section(
                    "通用与导航",
                    &[
                        ("⌘/Ctrl + K", "全局搜索与快速切换会话（Tab 切换全局消息）"),
                        ("⌘/Ctrl + F", "在当前会话内搜索消息或按日期跳转"),
                        ("⌘/Ctrl + 0", "打开收藏夹 (Saved Messages)"),
                        ("⌘/Ctrl + B", "展开 / 收起会话侧栏"),
                        ("⌘/Ctrl + .", "打开 / 关闭会话详情"),
                        ("⌘/Ctrl + ,", "打开应用设置"),
                        ("Alt + ↑ / ↓", "切换上 / 下一个会话"),
                        ("Ctrl + Tab", "切换会话分组"),
                    ],
                ))
                .child(section(
                    "输入、格式与媒体",
                    &[
                        ("Enter / Shift+Enter", "发送消息 / 插入换行"),
                        ("空输入框按 ↑", "编辑自己发送的上一条消息"),
                        ("⌘/Ctrl + ⇧B / I / U", "粗体 / 斜体 / 下划线"),
                        ("⌘/Ctrl + ⇧X / ⇧P", "删除线 / 剧透遮罩"),
                        ("⌘/Ctrl + O / ⇧O", "发送文件 / 发送照片"),
                        ("⌘/Ctrl + V", "直接粘贴截图或文件进入附件预览"),
                        ("⌘/Ctrl + Enter", "在附件预览弹窗中立即发送"),
                        (
                            "← / → / + / - / 0 / Space",
                            "大图预览翻页 / 缩放 / 动图暂停",
                        ),
                    ],
                ))
                .child(
                    view()
                        .rounded_xl()
                        .bg(FIELD)
                        .overflow_hidden()
                        .child(
                            row()
                                .px_3()
                                .py_2()
                                .hover(|s| s.bg(SURFACE_HOVER))
                                .on_press(move || show_advanced.update(|v| *v = !*v))
                                .child(
                                    text("进阶：键盘单键导航（可选）")
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(MUTED)
                                        .flex_1(),
                                )
                                .child(dynamic(move || {
                                    icon_sized(
                                        if show_advanced.get() {
                                            Icon::ChevronUp
                                        } else {
                                            Icon::ChevronDown
                                        },
                                        15.,
                                        MUTED,
                                    )
                                })),
                        )
                        .child(when(
                            move || show_advanced.get(),
                            move || {
                                section(
                                    "未聚焦输入框时的单键流",
                                    &[
                                        ("↑ / ↓  或  K / J", "上下选择时间线消息"),
                                        ("R / E / F / D", "回复 / 编辑 / 转发 / 删除选中消息"),
                                        ("C / X / ⇧V", "复制文字 / 表情回应 / 开启多选"),
                                        ("V / O / ⇧E", "大图预览 / 外部打开 / 另存为"),
                                        ("⇧J / B / P", "跳转引用 / 返回原位置 / 跳至置顶"),
                                        ("F7 / F8 / F9", "粘贴剪贴板 / 发送附件 / 代理设置"),
                                    ],
                                )
                            },
                        )),
                ),
        ),
    )
}

fn folders(b: Bridge) -> View {
    view()
        .flex_1()
        .gap_2()
        .test_id("folders")
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::CHAT_LIST | D::OVERLAY, |s| {
                view()
                    .gap_2()
                    .children(s.store.chat_lists().into_iter().enumerate().map(
                        |(i, (list, title))| {
                            let active = s.store.selected_list == list;
                            let unread = s.store.list_unread(list);
                            let mut item = row()
                                .px_3()
                                .py_2()
                                .gap_3()
                                .rounded_xl()
                                .bg(if active { ACTIVE } else { FIELD })
                                .hover(|s| s.bg(SURFACE_HOVER))
                                .test_id(&format!("pick-folder-{i}"))
                                .on_press(move || {
                                    batch(|| {
                                        b.dispatch(Cmd::SelectFolder(i));
                                        b.action(Action::Cancel);
                                    })
                                })
                                .child(icon_sized(Icon::Folder, 18., ACCENT))
                                .child(
                                    text(title)
                                        .flex_1()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM),
                                );
                            if unread > 0 {
                                item = item.child(
                                    note(unread.to_string())
                                        .px_2()
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(BRAND)
                                        .text_color(ON_BRAND),
                                );
                            }
                            if active {
                                item = item.child(icon_sized(Icon::Check, 16., ACCENT));
                            }
                            item
                        },
                    ))
            })
        })))
        .child(row().justify_end().child(cancel(b)))
}

fn choice(b: Bridge) -> View {
    view()
        .flex_1()
        .test_id("choice")
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::OVERLAY | D::TIMELINE, |s| {
                let c = s.choice.as_ref()?;
                let mut body = view().gap_2();
                if matches!(c.kind, teleaf_core::operations::Dialog::Poll { .. })
                    && let Some(p) = s.selected_message()?.poll()
                {
                    body = body.child(note(p.label()));
                    if p.is_quiz && (p.voted() || p.is_closed) {
                        if let Some(i) = p.correct_option_id {
                            body =
                                body.child(note(format!("正确选项：{}", i + 1)).text_color(ACCENT));
                        }
                        if !p.explanation.is_empty() {
                            body = body.child(text(p.explanation.clone()));
                        }
                    }
                }
                Some(
                    body.children(c.labels(s, 256).into_iter().enumerate().map(|(i, label)| {
                        row()
                            .px_3()
                            .min_h(px(42.))
                            .rounded_xl()
                            .bg(FIELD)
                            .hover(|s| s.bg(SURFACE_HOVER))
                            .test_id(&format!("choice-{i}"))
                            .on_press(move || b.action(Action::Choose(i)))
                            .child(
                                text(label)
                                    .flex_1()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(INK)
                                    .truncate(),
                            )
                            .child(icon_sized(Icon::ChevronRight, 15., MUTED))
                    })),
                )
            })
        })))
}
fn links(b: Bridge) -> View {
    view()
        .flex_1()
        .test_id("links")
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                Some(
                    view()
                        .gap_2()
                        .children(s.link_picker.as_ref()?.items.iter().enumerate().map(
                            |(i, item)| {
                                let (glyph, kind, target) = match item {
                                    LinkItem::InstantView(url) => {
                                        (Icon::Details, "即时阅读", url.as_str())
                                    }
                                    LinkItem::Url(url) => {
                                        (Icon::External, "打开链接", url.as_str())
                                    }
                                    LinkItem::Mention(name) => {
                                        (Icon::User, "打开会话", name.as_str())
                                    }
                                    LinkItem::Tag(tag) => (Icon::Search, "搜索标签", tag.as_str()),
                                };
                                row()
                                    .px_3()
                                    .py_2()
                                    .gap_3()
                                    .rounded_xl()
                                    .bg(FIELD)
                                    .hover(|s| s.bg(SURFACE_HOVER))
                                    .test_id(&format!("link-{i}"))
                                    .on_press(move || b.dispatch(Cmd::ChooseLink(i)))
                                    .child(icon_sized(glyph, 18., ACCENT))
                                    .child(
                                        view()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .gap(px(2.))
                                            .child(
                                                text(target.to_owned())
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .truncate(),
                                            )
                                            .child(note(kind)),
                                    )
                            },
                        )),
                )
            })
        })))
}
fn inline(b: Bridge) -> View {
    view()
        .flex_1()
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::OVERLAY | D::TIMELINE, |s| {
                let message_id = s.inline_picker.as_ref()?.message;
                let m = s.active_messages().iter().find(|m| m.id == message_id)?;
                Some(
                    view()
                        .gap_2()
                        .children(m.inline_buttons().map(|(row, col, item)| {
                            button(&item.text, move || {
                                b.dispatch(Cmd::TriggerInlineButton {
                                    message_id,
                                    row,
                                    col,
                                })
                            })
                            .test_id(&format!("inline-{row}-{col}"))
                        })),
                )
            })
        })))
}
fn blocks(s: &CoreState) -> Option<&[teleaf_core::instant_view::Block]> {
    match &s.instant_view.as_ref()?.state {
        State::Ready(article) => Some(&article.blocks),
        _ => None,
    }
}
fn reader(b: Bridge) -> View {
    view()
        .flex_1()
        .gap_2()
        .w_full()
        .max_w(px(680.))
        .self_center()
        .test_id("reader")
        .child(
            row()
                .justify_between()
                .child(dynamic(move || {
                    b.read(D::OVERLAY, |s| match &s.instant_view.as_ref()?.state {
                        State::Loading => Some(note("正在载入文章…")),
                        State::Failed => {
                            Some(note("无法获取文章，请使用浏览器").text_color(DANGER))
                        }
                        State::Ready(a) if a.partial => Some(note("部分排版或媒体须在浏览器查看")),
                        _ => None,
                    })
                }))
                .child(
                    row()
                        .gap_1()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .bg(FIELD)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .on_press(move || b.action(Action::OpenInstantViewBrowser))
                        .child(icon_sized(Icon::External, 14., ACCENT))
                        .child(note("在浏览器中打开").text_color(ACCENT)),
                ),
        )
        .child(
            list(
                move || b.read(D::OVERLAY, |s| blocks(s).map_or(0, |v| v.len())),
                move |at| {
                    dynamic(move || {
                        let index = at.index();
                        b.read(D::OVERLAY, |s| {
                            let block = blocks(s)?.get(index)?;
                            let label = block.text.clone();
                            let indent = px(f32::from(block.indent) * 14.);
                            let item: AnyElement = match block.kind {
                                Kind::Title => heading(label)
                                    .text_size(px(24.))
                                    .py_2()
                                    .ml(indent)
                                    .selectable(true)
                                    .into_element(),
                                Kind::Heading => heading(label)
                                    .text_size(px(17.5))
                                    .pt_3()
                                    .pb_1()
                                    .ml(indent)
                                    .selectable(true)
                                    .into_element(),
                                Kind::Body => text(label)
                                    .text_size(px(15.))
                                    .py_1()
                                    .ml(indent)
                                    .selectable(true)
                                    .into_element(),
                                Kind::Muted => note(label)
                                    .text_size(px(13.))
                                    .py_1()
                                    .ml(indent)
                                    .into_element(),
                                Kind::Divider => {
                                    view().my_3().h(px(1.)).w_full().bg(DIVIDER).into_element()
                                }
                                Kind::Quote => view()
                                    .my_1()
                                    .ml(indent)
                                    .pl_3()
                                    .py_2()
                                    .pr_2()
                                    .rounded_md()
                                    .bg(FIELD)
                                    .border_l(px(3.))
                                    .border_l_color(BRAND)
                                    .child(
                                        text(label)
                                            .italic()
                                            .text_size(px(14.5))
                                            .text_color(INK)
                                            .selectable(true),
                                    )
                                    .into_element(),
                                Kind::Code => view()
                                    .my_1()
                                    .ml(indent)
                                    .p_3()
                                    .rounded_xl()
                                    .bg(CODE_BG)
                                    .child(
                                        text(label)
                                            .text_size(px(13.))
                                            .font_family("monospace")
                                            .selectable(true),
                                    )
                                    .into_element(),
                            };
                            Some(item)
                        })
                    })
                },
            )
            .estimated_item_size(px(65.))
            .flex_1(),
        )
}

pub fn notices(b: Bridge) -> AnyElement {
    use nsh_base::{Anchor, ToastManager, ToastMotion, ToastOptions, toast, toast_stack};
    use std::time::{Duration, Instant};
    let motion = ToastMotion::default();
    let manager = stored(ToastManager::new(motion));
    let rev = signal(0u64);
    let notice = computed(move || {
        b.error
            .get()
            .map(|s| (s, true))
            .or_else(|| b.read(D::NOTICE, |s| Some((s.notice.clone()?, s.notice_error))))
    });
    effect(move || {
        let Some(value) = notice.get() else {
            let dismissed = manager.with(|m| !m.dismiss_all(Instant::now()).is_empty());
            if dismissed {
                rev.update(|r| *r += 1);
                spawn(async move {
                    timer_until(Instant::now() + motion.exit_duration).await;
                    manager.with(|m| m.advance(Instant::now(), false));
                    rev.update(|r| *r += 1);
                });
            }
            return;
        };
        let timeout = Duration::from_secs(4);
        manager.with(|m| {
            m.push(
                (),
                value,
                ToastOptions::timeout(Some(timeout)),
                Instant::now(),
            )
        });
        rev.update(|r| *r += 1);
        spawn(async move {
            for delay in [motion.duration, timeout, motion.exit_duration] {
                timer_until(Instant::now() + delay).await;
                manager.with(|m| m.advance(Instant::now(), false));
                rev.update(|r| *r += 1);
            }
            if b.error.get_untracked().is_some() {
                b.error.set(None);
            }
        });
    });
    toast_stack()
        .placement(Anchor::BottomCenter)
        .close_on_escape(false)
        .absolute()
        .bottom(px(84.))
        .w(px(320.))
        .self_center()
        .child(dynamic(move || {
            rev.get();
            manager.with(|m| {
                let (_, (msg, error), phase) = m.iter().next()?;
                Some(
                    toast().transition_status(phase).child(
                        view()
                            .test_id("notice")
                            .bg(PANEL)
                            .p_3()
                            .rounded_xl()
                            .child(text(msg.clone()).text_color(if *error { DANGER } else { INK })),
                    ),
                )
            })
        }))
        .into_element()
}
