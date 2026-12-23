use super::*;
use teleaf_core::{parity::MediaFilter, store::MediaKind};

pub fn close(b: Bridge, searching: Signal<Option<i64>>) {
    batch(|| {
        searching.set(None);
        b.dispatch(Cmd::ClearSearch);
    });
}
fn submit(b: Bridge, query: String, filter: MediaFilter) {
    if query.trim().is_empty() && filter == MediaFilter::All {
        b.dispatch(Cmd::ClearSearch);
    } else {
        b.dispatch(Cmd::SearchChat { query, filter });
    }
}
pub fn toolbar(b: Bridge, searching: Signal<Option<i64>>) -> View {
    use MediaFilter::*;
    let (initial, kind) = b.read(D::default(), |s| {
        (
            s.search_query.clone(),
            if s.show_search { s.parity.filter } else { All },
        )
    });
    let query = signal(initial);
    let filter = signal(kind);
    let cursor = signal(0usize);
    let find = move || {
        cursor.set(0);
        submit(b, query.get_untracked(), filter.get_untracked());
    };
    let cancel = move || close(b, searching);
    let step_hit = move |delta: isize| {
        let target = b.read(D::default(), |s| {
            let len = s.store.search_results.len();
            if len == 0 {
                return None;
            }
            let next =
                ((cursor.get_untracked() as isize + delta).rem_euclid(len as isize)) as usize;
            cursor.set(next);
            s.store.search_results.get(next).map(|m| m.id)
        });
        if let Some(id) = target {
            b.dispatch(Cmd::JumpToMessage(id));
        }
    };
    let has_results = computed(move || b.read(D::TIMELINE, |s| s.show_search));
    let desktop = use_context::<DesktopWindow>().is_some();
    view()
        .bg(PANEL)
        .border_b_1()
        .border_b_color(DIVIDER)
        .px_3()
        .py_2()
        .h(move || {
            px(if has_results.get() {
                let height = window().height.0;
                let minimum = if desktop {
                    (height - 240.).clamp(144., 168.)
                } else {
                    168.
                };
                (height * 0.30).clamp(minimum, 256.)
            } else {
                88.
            })
        })
        .gap_1()
        .test_id("search")
        .child(
            row()
                .gap_1()
                .child(
                    field("搜索消息，或输入 /date YYYY-MM-DD")
                        .test_id("keyword")
                        .auto_focus(true)
                        .flex_1()
                        .min_w(px(0.))
                        .py_1()
                        .max_length(256)
                        .value(move || query.get())
                        .on_change(move |v: &str| query.set(v.into()))
                        .on_submit(move |_: &str| find()),
                )
                .child(dynamic(move || {
                    let total = b.read(D::TIMELINE, |s| {
                        if s.show_search {
                            Some(s.store.search_results.len())
                        } else {
                            None
                        }
                    })?;
                    let cur = if total == 0 {
                        "0 条".to_owned()
                    } else {
                        format!("{} / {}", cursor.get().min(total - 1) + 1, total)
                    };
                    Some(
                        row()
                            .gap(px(2.))
                            .child(note(cur).px_1())
                            .child(icon_btn(Icon::ChevronUp, "上一条匹配", move || {
                                step_hit(-1)
                            }))
                            .child(icon_btn(Icon::ChevronDown, "下一条匹配", move || {
                                step_hit(1)
                            })),
                    )
                }))
                .child(btn_primary("查找", find))
                .child(icon_btn(Icon::Close, "关闭搜索", cancel).test_id("dismiss")),
        )
        .child(dynamic(move || {
            scroll().horizontal().h(px(34.)).flex_none().child(
                row().gap_1().children(
                    [
                        All,
                        Photo,
                        Document,
                        Link,
                        Voice,
                        Video,
                        Audio,
                        Animation,
                        UnreadMention,
                        Pinned,
                    ]
                    .map(|f| {
                        chip(f.label(), filter.get() == f, move || {
                            filter.set(f);
                            find();
                        })
                        .test_id(&format!("filter-{f:?}"))
                    }),
                ),
            )
        }))
        .child(when(
            move || has_results.get(),
            move || {
                view()
                    .flex_1()
                    .gap_1()
                    .child(
                        list(
                            move || b.read(D::TIMELINE, |s| s.store.search_results.len()),
                            move |at| {
                                dynamic(move || {
                                    let index = at.index();
                                    b.read(D::TIMELINE, |s| {
                                        let m = s.store.search_results.get(index)?;
                                        let id = m.id;
                                        let author = s.store.sender_label(m);
                                        let peer = avatar::peer(m.sender);
                                        let avatar_file = m
                                            .sender
                                            .and_then(|snd| s.store.sender_avatar(snd))
                                            .map(|a| a.file_id);
                                        let stamp = m
                                            .info
                                            .stamp
                                            .map(|st| format!("{} {}", st.date(), st.time()))
                                            .unwrap_or_default();
                                        let kind_tag = m.media.as_ref().map(|med| match med.kind {
                                            MediaKind::Photo => "图片",
                                            MediaKind::Sticker => "贴纸",
                                            MediaKind::Animation => "GIF",
                                            MediaKind::Voice => "语音",
                                            MediaKind::Video => "视频",
                                            MediaKind::Document => "文件",
                                        });
                                        let snippet = if m.has_spoiler() {
                                            "••••".to_owned()
                                        } else if let Some((clean, _)) = timeline::clean_body(m) {
                                            clean.chars().take(180).collect()
                                        } else if let Some(meta) = &m.info.extras().media_meta
                                            && !meta.file_name.is_empty()
                                        {
                                            meta.file_name.clone()
                                        } else {
                                            m.text.chars().take(180).collect()
                                        };
                                        let mut top = row().gap_2().child(
                                            text(author.clone())
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(ACCENT)
                                                .flex_1()
                                                .truncate(),
                                        );
                                        if let Some(tag) = kind_tag {
                                            top = top.child(
                                                note(tag)
                                                    .text_size(px(10.5))
                                                    .px_2()
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .bg(ACTIVE)
                                                    .text_color(ACCENT),
                                            );
                                        }
                                        if !stamp.is_empty() {
                                            top = top.child(note(stamp).text_size(px(11.)));
                                        }
                                        Some(
                                            row()
                                                .px_2()
                                                .py_2()
                                                .gap_2()
                                                .rounded_xl()
                                                .hover(|s| s.bg(SURFACE_HOVER))
                                                .test_id(&format!("result-{id}"))
                                                .on_press(move || {
                                                    batch(|| {
                                                        searching.set(None);
                                                        b.dispatch(Cmd::JumpToMessage(id));
                                                    })
                                                })
                                                .child(avatar::face(
                                                    b,
                                                    peer,
                                                    &author,
                                                    avatar_file,
                                                    32.,
                                                ))
                                                .child(
                                                    view()
                                                        .flex_1()
                                                        .min_w(px(0.))
                                                        .gap(px(2.))
                                                        .child(top)
                                                        .child(
                                                            text(snippet)
                                                                .text_size(px(13.))
                                                                .truncate(),
                                                        ),
                                                ),
                                        )
                                    })
                                })
                            },
                        )
                        .flex_1()
                        .estimated_item_size(px(58.))
                        .empty(
                            note("未找到匹配消息 · 支持输入 /date YYYY-MM-DD 按日期跳转")
                                .py_3()
                                .self_center(),
                        ),
                    )
                    .child(when(
                        move || b.read(D::TIMELINE, |s| s.search_has_more()),
                        move || button("更多结果", move || b.dispatch(Cmd::MoreSearch)),
                    ))
            },
        ))
}
