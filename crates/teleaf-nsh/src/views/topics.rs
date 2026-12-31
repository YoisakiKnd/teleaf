use super::*;
use teleaf_core::store::ForumTopic;

fn topic_row(t: &ForumTopic, title: Text) -> View {
    let mut line = row().gap_1();
    if t.pinned {
        line = line.child(icon_sized(Icon::Pushpin, 14., ACCENT));
    }
    line = line.child(title);
    if t.closed {
        line = line.child(note("已关闭").flex_none());
    }
    if t.unread > 0 {
        line = line.child(
            note(t.unread.to_string())
                .flex_none()
                .px_2()
                .py(px(1.))
                .rounded_full()
                .bg(BRAND)
                .text_color(ON_BRAND),
        );
    }
    line
}

pub fn panel(b: Bridge) -> View {
    let new_topic = signal(String::new());
    view()
        .flex_1()
        .gap_2()
        .test_id("topics")
        .child(
            row()
                .gap_1()
                .child(
                    field("输入新话题名称…")
                        .flex_1()
                        .max_length(64)
                        .test_id("new-topic-input")
                        .value(move || new_topic.get())
                        .on_change(move |v: &str| new_topic.set(v.to_owned())),
                )
                .child(
                    btn_primary("新建话题", move || {
                        let name = new_topic.get_untracked();
                        if !name.trim().is_empty() {
                            b.dispatch(Cmd::CreateForumTopic(name));
                            new_topic.set(String::new());
                        }
                    })
                    .test_id("new-topic-submit"),
                ),
        )
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::OVERLAY | D::CHAT_INFO | D::ACTIVE_CHAT, |s| {
                let c = s.store.chat(s.store.active_chat?)?;
                if c.topics.is_empty() {
                    return Some(view().py_8().items_center().child(note("暂无话题")));
                }
                Some(view().gap_2().children(c.topics.iter().map(|t| {
                    let id = t.thread_id;
                    let closed = t.closed;
                    let selected = c.active_topic.as_ref().is_some_and(|(tid, _)| *tid == id);
                    let mut header = topic_row(
                        t,
                        heading(&t.title).text_size(px(14.5)).flex_1().min_w(px(0.)),
                    );
                    if selected {
                        header = header.child(icon_sized(Icon::Check, 16., ACCENT));
                    }
                    header = header.child(
                        button(if closed { "重开" } else { "关闭" }, move || {
                            b.dispatch(Cmd::ToggleForumTopicClosed {
                                topic_id: id,
                                closed: !closed,
                            })
                        })
                        .test_id(&format!("topic-toggle-{id}")),
                    );
                    view()
                        .p_3()
                        .gap_1()
                        .min_h(px(44.))
                        .rounded_xl()
                        .bg(if selected { ACTIVE } else { FIELD })
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .test_id(&format!("topic-{id}"))
                        .role(AccessibilityRole::Button)
                        .accessibility_state(move || nsh_core::AccessibilityState {
                            selected,
                            ..Default::default()
                        })
                        .child(header)
                        .child(
                            (!t.last_preview.is_empty()).then(|| note(&t.last_preview).truncate()),
                        )
                        .on_press(move || b.dispatch(Cmd::SelectTopic(id)))
                })))
            })
        })))
}

pub fn banner(b: Bridge, id: i64) -> AnyElement {
    let desktop = use_context::<DesktopWindow>().is_some();
    let bar_h = move || px(if touch_compact(desktop) { 48. } else { 38. });
    dynamic(move || {
        b.read(D::ACTIVE_CHAT | D::CHAT_INFO | D::TIMELINE, |s| {
            if let Some(thread) = &s.active_thread {
                return Some(
                    row()
                        .h(bar_h)
                        .px_3()
                        .bg(PANEL)
                        .border_b_1()
                        .border_b_color(DIVIDER)
                        .child(icon_sized(Icon::Reply, 15., ACCENT))
                        .child(note(&thread.title).flex_1().truncate().text_color(INK))
                        .child(button("返回原帖", move || b.dispatch(Cmd::ExitThread)))
                        .into_element(),
                );
            }
            let c = s.store.chat(id)?;
            if !c.is_forum {
                return None;
            }
            let active_id = c.active_topic.as_ref().map(|(tid, _)| *tid);
            let mut strip = row()
                .px_3()
                .gap_1()
                .child(button("话题", move || b.dispatch(Cmd::OpenTopics)));
            if let Some((tid, title)) = &c.active_topic {
                let current = c.topics.iter().find(|t| t.thread_id == *tid);
                let title = note(current.map_or(title, |t| &t.title))
                    .max_w(px(150.))
                    .truncate()
                    .text_color(ACCENT);
                let label = match current {
                    Some(t) => topic_row(t, title),
                    None => row().child(title),
                };
                strip = strip
                    .child(
                        label
                            .test_id(&format!("active-topic-{tid}"))
                            .px_2()
                            .py_1()
                            .rounded_full()
                            .bg(ACTIVE),
                    )
                    .child(button("退出话题", move || b.dispatch(Cmd::ExitTopic)));
            }
            for t in c.topics.iter().take(8) {
                let tid = t.thread_id;
                if active_id == Some(tid) {
                    continue;
                }
                strip = strip.child(
                    topic_row(t, note(&t.title).max_w(px(180.)).truncate().text_color(INK))
                        .min_h(move || px(if touch_compact(desktop) { 44. } else { 30. }))
                        .px_2()
                        .py_1()
                        .rounded_full()
                        .bg(FIELD)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .test_id(&format!("topic-shortcut-{tid}"))
                        .on_press(move || b.dispatch(Cmd::SelectTopic(tid))),
                );
            }
            Some(
                scroll()
                    .horizontal()
                    .h(bar_h)
                    .flex_none()
                    .bg(PANEL)
                    .border_b_1()
                    .border_b_color(DIVIDER)
                    .child(strip)
                    .into_element(),
            )
        })
    })
    .into_element()
}
