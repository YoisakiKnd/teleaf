use super::*;

pub fn panel(b: Bridge) -> View {
    view()
        .flex_1()
        .test_id("topics")
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::OVERLAY | D::CHAT_INFO, |s| {
                let c = s.store.chat(s.store.active_chat?)?;
                Some(view().gap_2().children(c.topics.iter().map(|t| {
                    let id = t.thread_id;
                    let unread = t.unread;
                    let label = format!(
                        "{}# {}{}",
                        if t.pinned { "★ " } else { "" },
                        t.title,
                        if t.closed { " · 已关闭" } else { "" },
                    );
                    let mut header =
                        row().child(heading(label).text_size(px(14.5)).flex_1().truncate());
                    if unread > 0 {
                        header = header.child(
                            note(format!("{unread} 未读"))
                                .px_2()
                                .py(px(1.))
                                .rounded_full()
                                .bg(BRAND)
                                .text_color(ON_BRAND),
                        );
                    }
                    view()
                        .p_3()
                        .gap_1()
                        .rounded_xl()
                        .bg(FIELD)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .test_id(&format!("topic-{id}"))
                        .child(header)
                        .child(note(&t.last_preview).truncate())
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
            if let Some((_, title)) = &c.active_topic {
                strip = strip
                    .child(
                        note(format!("# {title}"))
                            .px_2()
                            .py_1()
                            .rounded_full()
                            .bg(ACTIVE)
                            .text_color(ACCENT),
                    )
                    .child(button("退出话题", move || b.dispatch(Cmd::ExitTopic)));
            }
            for t in c.topics.iter().take(8) {
                let tid = t.thread_id;
                let selected = active_id == Some(tid);
                if selected {
                    continue;
                }
                let label = if t.unread > 0 {
                    format!("# {} · {}", t.title, t.unread)
                } else {
                    format!("# {}", t.title)
                };
                strip = strip.child(
                    view()
                        .px_2()
                        .py_1()
                        .rounded_full()
                        .bg(FIELD)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .on_press(move || b.dispatch(Cmd::SelectTopic(tid)))
                        .child(note(label).text_color(INK)),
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
