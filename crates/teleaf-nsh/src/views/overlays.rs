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
    let max_width = if compact { 420. } else { 560. };
    nsh_base::dialog()
        .animation(ModalAnimation::Fade)
        .presentation(if full {
            ModalPresentation::FullScreen
        } else {
            ModalPresentation::FormSheet
        })
        .close_on_escape(false)
        .on_cancel(close)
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
                        .max_h(px(if full {
                            4000.
                        } else if compact {
                            320.
                        } else {
                            580.
                        }))
                        .bg(PANEL)
                        .rounded_xl()
                        .max_w(px(if full { 4000. } else { max_width }))
                        .self_center()
                        .p_3()
                        .gap_3()
                        .child(
                            row()
                                .child(heading(title).flex_1())
                                .child(button("关闭", close).test_id("dismiss")),
                        )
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
        Layer::Choice => ("请选择", choice(b)),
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

fn help(b: Bridge) -> View {
    view()
        .flex_1()
        .gap_2()
        .child(shortcuts())
        .child(row().justify_end().child(cancel(b)))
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
    view().flex_1().gap_2().test_id("help").child(
        scroll().flex_1().child(
            view()
                .gap_3()
                .child(section(
                    "会话与全局导航",
                    &[
                        ("⌘/Ctrl + K", "侧栏实时搜索（Tab 切换会话 / 全局消息）"),
                        (
                            "⌘/Ctrl + F  或  /",
                            "会话内搜索（支持 /date YYYY-MM-DD 跳日期）",
                        ),
                        ("⌘/Ctrl + 0", "一键打开收藏夹 (Saved Messages)"),
                        ("Alt + ↑ / ↓", "快速切换上 / 下一个会话"),
                        ("Ctrl + Tab  或  [ ]", "切换聊天分组（文件夹）"),
                        ("⌘/Ctrl + B", "展开 / 折叠左侧会话栏"),
                        ("⌘/Ctrl + .  或  ⇧I", "展开 / 关闭右侧会话详情"),
                        ("F9", "随时打开网络代理设置（含登录页）"),
                    ],
                ))
                .child(section(
                    "发消息与媒体附件",
                    &[
                        ("空输入框按 ↑", "快速编辑自己发送的上一条文字消息"),
                        ("Enter / Shift+Enter", "发送消息 / 换行"),
                        ("右键点击发送按钮", "切换静音发送（不打扰对方）"),
                        ("⌘/Ctrl + O", "选择本地文件或照片发送"),
                        ("F7  或  ⌘/Ctrl + V", "直接粘贴剪贴板截图、文件或文字"),
                        ("⌘/Ctrl + Enter  或  F8", "在附件预览窗口立即确认发送"),
                        ("@ / : 触发补全", "↑↓ 选择成员、命令或表情，Tab 补全"),
                    ],
                ))
                .child(section(
                    "时间线单键流（未聚焦输入框时）",
                    &[
                        ("↑ / ↓  或  K / J", "在聊天记录中上下选择消息"),
                        ("R / E / F", "回复 / 编辑 / 转发选中消息"),
                        ("⇧S / ⇧D", "快速收藏到收藏夹 / 复读到当前会话"),
                        ("C / X / ⇧V", "复制文字 / 表情回应 / 开启多选"),
                        (
                            "V / O / ⇧E",
                            "大图预览（动图 Space 暂停）/ 外部打开 / 另存为",
                        ),
                        ("⇧J / B / P", "跳转引用消息 / 返回原位置 / 跳至置顶"),
                        ("D / Esc", "删除选中消息 / 取消选择或返回"),
                    ],
                )),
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
                let mut body = view().gap_2().child(heading(c.title.clone()));
                if matches!(c.kind, teleaf_core::operations::Dialog::Poll { .. })
                    && let Some(p) = s.selected_message()?.poll()
                {
                    body = body.child(note(p.label()));
                    if p.is_quiz && (p.voted() || p.is_closed) {
                        if let Some(i) = p.correct_option_id {
                            body =
                                body.child(note(format!("正确选项：{}", i + 1)).text_color(ACCENT));
                        }
                        body = body.child(text(p.explanation.clone()));
                    }
                }
                Some(
                    body.children(c.labels(s, 256).into_iter().enumerate().map(|(i, label)| {
                        action(b, &label, Action::Choose(i)).test_id(&format!("choice-{i}"))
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
                                let label = match item {
                                    LinkItem::InstantView(url) => format!("即时阅读 · {url}"),
                                    LinkItem::Url(url) => format!("打开 · {url}"),
                                    LinkItem::Mention(name) => format!("会话 · {name}"),
                                    LinkItem::Tag(tag) => format!("搜索 · {tag}"),
                                };
                                button(label, move || b.dispatch(Cmd::ChooseLink(i)))
                                    .test_id(&format!("link-{i}"))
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
        .test_id("reader")
        .child(action(b, "在浏览器中打开", Action::OpenInstantViewBrowser))
        .child(dynamic(move || {
            b.read(D::OVERLAY, |s| match &s.instant_view.as_ref()?.state {
                State::Loading => Some(note("正在载入…")),
                State::Failed => Some(note("无法获取文章，请使用浏览器")),
                State::Ready(a) if a.partial => Some(note("部分内容须在浏览器查看")),
                _ => None,
            })
        }))
        .child(
            list(
                move || b.read(D::OVERLAY, |s| blocks(s).map_or(0, |v| v.len())),
                move |at| {
                    dynamic(move || {
                        let index = at.index();
                        b.read(D::OVERLAY, |s| {
                            let block = blocks(s)?.get(index)?;
                            let label = block.text.clone();
                            let line = match block.kind {
                                Kind::Title => heading(label).text_size(px(24.)),
                                Kind::Heading => heading(label),
                                Kind::Body => text(label),
                                Kind::Muted => note(label),
                                Kind::Divider => note("────────────"),
                                Kind::Quote => text(label).italic().text_color(ACCENT),
                                Kind::Code => text(label).font_family("monospace").bg(FIELD).p_2(),
                            };
                            Some(line.py_2().ml(px(f32::from(block.indent) * 12.)))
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
        let Some(value) = notice.get() else { return };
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
