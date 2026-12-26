use super::*;

pub(super) fn set_query(b: Bridge, query: String, global_messages: bool) {
    b.dispatch(Cmd::SetQuickSwitchQuery {
        query,
        global_messages,
    });
}

pub(super) fn query_value(b: Bridge) -> String {
    b.read(D::OVERLAY, |s| {
        s.quick_switcher
            .as_ref()
            .map(|q| q.query.clone())
            .unwrap_or_default()
    })
}

pub(super) fn open_hit(b: Bridge, in_chat: Signal<bool>, id: i64, hit: Option<(i64, i64)>) {
    batch(|| {
        if let Some((chat_id, message_id)) = hit {
            b.dispatch(Cmd::OpenGlobalSearchHit {
                chat_id,
                message_id,
            });
        } else if id == 0 {
            b.dispatch(Cmd::CloseOverlays);
            b.action(Action::Saved);
        } else {
            b.dispatch(Cmd::SelectChat(id));
        }
        in_chat.set(true);
    });
}

pub(super) fn bind_keys(b: Bridge, index: Signal<usize>, scroller: ElementRef) {
    let ime = use_context::<Ime>();
    let opts = || KeyOptions {
        when: nsh_core::keymap::When::Always,
        ..Default::default()
    };
    for (key, step) in [("up", -1isize), ("down", 1)] {
        on_key_with(key, opts(), move |_| {
            if ime.is_some_and(|ime| ime.0.get_untracked()) {
                return;
            }
            let (count, more) = b.read(D::default(), |s| {
                (s.quick_entries().len(), s.global_has_more())
            });
            if step > 0 && index.get_untracked() + 1 >= count && more {
                b.action(Action::MoreGlobal);
                return;
            }
            index.update(|i| *i = i.saturating_add_signed(step).min(count.saturating_sub(1)));
            scroller.scroll_to_offset(
                px(index.get_untracked().saturating_sub(2) as f32 * 60.),
                false,
            );
        });
    }
    on_key_with("tab", opts(), move |_| {
        if ime.is_some_and(|ime| ime.0.get_untracked()) {
            return;
        }
        let next_mode = b.read(D::default(), |s| !s.global_message_mode());
        index.set(0);
        set_query(b, query_value(b), next_mode);
    });
}

pub(super) fn submit_selected(b: Bridge, in_chat: Signal<bool>, index: Signal<usize>) {
    let target = b.read(D::default(), |s| {
        let entries = s.quick_entries();
        if entries.is_empty() {
            return None;
        }
        let i = index.get_untracked().min(entries.len() - 1);
        let hit = if s.global_message_mode() {
            // Global rows use result indices (including zero), not chat IDs.
            Some(s.global_hit_key(i)?)
        } else {
            None
        };
        Some((entries[i].0, hit))
    });
    if let Some((id, hit)) = target {
        open_hit(b, in_chat, id, hit);
    }
}

fn result_detail(username: &str, excerpt: &str) -> View {
    let mut detail = row().gap_1();
    if !username.is_empty() {
        detail = detail.child(
            note(format!("@{}", username.trim_start_matches('@')))
                .text_color(ACCENT)
                .max_w(percentage(if excerpt.is_empty() { 1. } else { 0.55 }))
                .truncate(),
        );
    }
    detail.child(note(excerpt).text_size(px(12.5)).flex_1().truncate())
}

pub(super) fn results_body(
    b: Bridge,
    in_chat: Signal<bool>,
    index: Signal<usize>,
    scroller: ElementRef,
) -> View {
    let global = computed(move || b.read(D::OVERLAY, |s| s.global_message_mode()));
    view()
        .flex_1()
        .test_id("switcher")
        .child(dynamic(move || {
            let is_global = global.get();
            row()
                .px_2()
                .h(px(38.))
                .border_b_1()
                .border_b_color(DIVIDER)
                .child(underline_tab("会话", !is_global, move || {
                    index.set(0);
                    set_query(b, query_value(b), false);
                }))
                .child(underline_tab("全局消息", is_global, move || {
                    index.set(0);
                    set_query(b, query_value(b), true);
                }))
                .child(view().flex_1())
                .child(when(
                    || !cfg!(any(target_os = "ios", target_os = "android")),
                    || note("Tab 切换").text_size(px(11.)),
                ))
        }))
        .child(
            scroll()
                .element_ref(&scroller)
                .flex_1()
                .p_2()
                .child(dynamic(move || {
                    b.read(D::OVERLAY | D::CHAT_LIST, |s| {
                        let entries = s.quick_entries();
                        let is_global = s.global_message_mode();
                        if entries.is_empty() {
                            return view()
                                .py_8()
                                .items_center()
                                .gap_1()
                                .child(
                                    text(if is_global {
                                        s.global_search_status().unwrap_or("没有匹配的消息")
                                    } else {
                                        "没有匹配的会话"
                                    })
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(INK),
                                )
                                .child(note(if is_global {
                                    "输入关键词搜索全部聊天记录"
                                } else {
                                    "尝试会话名称、@用户名或切换到全局消息"
                                }));
                        }
                        let count = entries.len();
                        let mut body = view().gap_1();
                        for (i, (id, title, preview, remote)) in entries.into_iter().enumerate() {
                            let hit = if is_global {
                                let Some(key) = s.global_hit_key(i) else {
                                    continue;
                                };
                                Some(key)
                            } else {
                                None
                            };
                            let title = if !is_global && id == 0 {
                                "收藏夹".into()
                            } else {
                                title
                            };
                            let chat_id = hit.map_or(id, |(c, _)| c);
                            let key = hit.map_or_else(
                                || format!("quick-{id}"),
                                |(c, m)| format!("hit-{c}-{m}"),
                            );
                            let chat = (chat_id != 0).then(|| s.store.chat(chat_id)).flatten();
                            let avatar_view = if let Some(c) = chat {
                                avatar::chat(b, &s.store, c, 40., PANEL)
                            } else {
                                avatar::face(b, chat_id, &title, None, 40.)
                            };
                            let mut top_row = row().gap_1().child(
                                text(title)
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(INK)
                                    .flex_1()
                                    .truncate(),
                            );
                            if remote {
                                top_row = top_row.child(
                                    note("全局")
                                        .text_size(px(10.5))
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(SURFACE_ELEVATED),
                                );
                            } else if !is_global && let Some(c) = chat {
                                if let Some(stamp) = c.last_stamp {
                                    let today = teleaf_core::calendar::local(
                                        teleaf_core::store::unix_now(),
                                    );
                                    top_row = top_row.child(
                                        text(chat_list::chat_time(stamp, today))
                                            .text_size(px(11.))
                                            .text_color(MUTED),
                                    );
                                }
                                if c.unread > 0 {
                                    top_row = top_row.child(
                                        view()
                                            .min_w(px(19.))
                                            .h(px(18.))
                                            .px(px(5.))
                                            .rounded_full()
                                            .items_center()
                                            .justify_center()
                                            .bg(if c.muted { BADGE_MUTED } else { BRAND })
                                            .child(
                                                text(if c.unread > 999 {
                                                    "999+".into()
                                                } else {
                                                    c.unread.to_string()
                                                })
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if c.muted { INK } else { ON_BRAND }),
                                            ),
                                    );
                                }
                            }
                            // Message hits have their own masked excerpt and no timestamp.
                            let detail = if is_global || id == 0 {
                                result_detail("", &preview)
                            } else if let Some(c) = chat {
                                result_detail(&c.username, &c.preview)
                            } else {
                                let username = s
                                    .store
                                    .global_chat_results
                                    .iter()
                                    .find(|c| c.id == id)
                                    .map_or("", |c| c.username.as_str());
                                result_detail(username, &preview)
                            };
                            let selected = move || index.get().min(count - 1) == i;
                            body = body.child(
                                row()
                                    .h(px(58.))
                                    .flex_none()
                                    .px_2()
                                    .gap_3()
                                    .role(AccessibilityRole::Button)
                                    .accessibility_state(move || nsh_core::AccessibilityState {
                                        selected: selected(),
                                        ..Default::default()
                                    })
                                    .bg(move || if selected() { ACTIVE } else { PANEL })
                                    .hover(|s| s.bg(SURFACE_HOVER))
                                    .rounded_xl()
                                    .test_id(&key)
                                    .on_press(move || open_hit(b, in_chat, id, hit))
                                    .child(avatar_view)
                                    .child(
                                        view()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .gap(px(2.))
                                            .child(top_row)
                                            .child(detail),
                                    ),
                            );
                        }
                        if let Some(status) = s.global_search_status() {
                            body = body.child(note(status));
                        }
                        if s.global_has_more() {
                            body = body.child(action(b, "更多结果", Action::MoreGlobal));
                        }
                        body
                    })
                })),
        )
}

pub fn panel(b: Bridge, in_chat: Signal<bool>) -> View {
    let index = signal(0usize);
    let scroller = element_ref();
    bind_keys(b, index, scroller);
    let global = computed(move || b.read(D::OVERLAY, |s| s.global_message_mode()));
    view()
        .flex_1()
        .gap_2()
        .child(
            field("会话、联系人或关键词")
                .max_length(128)
                .auto_focus(true)
                .test_id("quick-query")
                .value(move || query_value(b))
                .on_change(move |v: &str| {
                    index.set(0);
                    set_query(b, v.into(), global.get_untracked());
                })
                .on_submit(move |_: &str| submit_selected(b, in_chat, index)),
        )
        .child(results_body(b, in_chat, index, scroller))
}
