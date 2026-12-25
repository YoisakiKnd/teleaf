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
    let current_hit = signal(None::<i64>);
    let hits = element_ref();
    let cursor = computed(move || {
        let id = current_hit.get()?;
        b.read(D::TIMELINE, |s| {
            s.store.search_results.iter().position(|m| m.id == id)
        })
    });
    effect(move || {
        if let Some(index) = cursor.get() {
            hits.scroll_to_index(index as u32, percentage(0.5), px(0.), false);
        }
    });
    let edits = signal(0u64);
    let submitted = stored(0u64);
    // The pin banner and the shared-media panel can replace an open search.
    let current = computed(move || {
        b.read(D::TIMELINE, |s| {
            s.show_search
                .then(|| (s.search_query.clone(), s.parity.filter))
        })
    });
    effect(move || {
        if let Some((term, kind)) = current.get() {
            submitted.replace(edits.get_untracked());
            query.set(term);
            filter.set(kind);
            current_hit.set(None);
        }
    });
    let find = move || {
        submitted.replace(edits.get_untracked());
        current_hit.set(None);
        submit(b, query.get_untracked(), filter.get_untracked());
    };
    effect(move || {
        let stamp = edits.get();
        if stamp == submitted.get() || query.get_untracked().trim_start().starts_with("/date") {
            return;
        }
        set_timeout(std::time::Duration::from_millis(260), move || {
            if edits.get_untracked() == stamp && submitted.get() != stamp {
                find();
            }
        });
    });
    let cancel = move || close(b, searching);
    let step_hit = move |delta: isize| {
        let target = b.read(D::default(), |s| {
            let len = s.store.search_results.len();
            if len == 0 {
                return None;
            }
            let next = cursor.get_untracked().map_or_else(
                || if delta > 0 { 0 } else { len - 1 },
                |i| ((i as isize + delta).rem_euclid(len as isize)) as usize,
            );
            s.store.search_results.get(next).map(|m| m.id)
        });
        if let Some(id) = target {
            current_hit.set(Some(id));
            b.dispatch(Cmd::StepSearch(id));
        }
    };
    let has_results = computed(move || b.read(D::TIMELINE, |s| s.show_search));
    let desktop = use_context::<DesktopWindow>().is_some();
    let touch = move || touch_compact(desktop);
    let date_btn = element_ref();
    let date_open = signal(false);
    let now_stamp = teleaf_core::calendar::local(teleaf_core::store::unix_now());
    let (init_y, init_m, init_d) =
        now_stamp.map_or((2026i32, 1u8, 1u8), |st| (st.year, st.month, st.day));
    let pick_y = signal(init_y);
    let pick_m = signal(init_m);
    let pick_d = signal(init_d);
    let jump_date = move |y: i32, m: u8, d: u8| {
        date_open.set(false);
        let q = format!("/date {y:04}-{m:02}-{d:02}");
        query.set(q.clone());
        submitted.replace(edits.get_untracked());
        b.dispatch(Cmd::SearchChat {
            query: q,
            filter: All,
        });
    };
    let jump_days_ago = move |days: i64| {
        let ts = teleaf_core::store::unix_now().saturating_sub(days * 86_400);
        if let Some(st) = teleaf_core::calendar::local(ts) {
            jump_date(st.year, st.month, st.day);
        }
    };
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
            } else if touch() {
                108.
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
                    field("搜索消息…")
                        .test_id("keyword")
                        .auto_focus(true)
                        .flex_1()
                        .min_w(px(0.))
                        .py_1()
                        .max_length(256)
                        .value(move || query.get())
                        .on_change(move |v: &str| {
                            if v == query.get_untracked() {
                                return;
                            }
                            searching.set(b.read(D::default(), |s| s.store.active_chat));
                            query.set(v.into());
                            current_hit.set(None);
                            b.dispatch(Cmd::ClearSearch);
                            edits.update(|n| *n = n.wrapping_add(1));
                        })
                        .on_submit(move |_: &str| find()),
                )
                .child(
                    icon_btn_state(
                        Icon::Calendar,
                        "按日期跳转",
                        move || date_open.get(),
                        move || date_open.update(|v| *v = !*v),
                    )
                    .element_ref(&date_btn)
                    .test_id("search-date"),
                )
                .child(dynamic(move || {
                    let total = b.read(D::TIMELINE, |s| {
                        if s.show_search {
                            Some(s.store.search_results.len())
                        } else {
                            None
                        }
                    })?;
                    let cur = if b.read(D::TIMELINE, |s| s.search_pending()) {
                        "查找中…".to_owned()
                    } else if b.read(D::TIMELINE, |s| s.search_failed()) {
                        "搜索失败".to_owned()
                    } else if let Some(i) = cursor.get().filter(|i| *i < total) {
                        format!("{} / {}", i + 1, total)
                    } else {
                        format!("{total} 条")
                    };
                    Some(
                        row()
                            .gap(px(2.))
                            .child(note(cur).px_1())
                            .child(
                                icon_btn(Icon::ChevronUp, "上一条匹配", move || step_hit(-1))
                                    .test_id("search-prev"),
                            )
                            .child(
                                icon_btn(Icon::ChevronDown, "下一条匹配", move || step_hit(1))
                                    .test_id("search-next"),
                            ),
                    )
                }))
                .child(btn_primary("查找", find))
                .child(icon_btn(Icon::Close, "关闭搜索", cancel).test_id("dismiss")),
        )
        .child(dynamic(move || {
            scroll()
                .horizontal()
                .h(move || px(if touch() { 44. } else { 34. }))
                .flex_none()
                .child(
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
                                        let snippet =
                                            if let Some((_, base)) = timeline::clean_body(m) {
                                                m.snippet(base, 180)
                                            } else if let Some(meta) = &m.info.extras().media_meta
                                                && !meta.file_name.is_empty()
                                            {
                                                meta.file_name.clone()
                                            } else {
                                                m.snippet(0, 180)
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
                                                .bg(move || {
                                                    if current_hit.get() == Some(id) {
                                                        ACTIVE
                                                    } else {
                                                        PANEL
                                                    }
                                                })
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
                        .element_ref(&hits)
                        .estimated_item_size(px(58.))
                        .empty(
                            text(move || {
                                b.read(D::TIMELINE, |s| {
                                    if s.search_pending() {
                                        "正在搜索…"
                                    } else if s.search_failed() {
                                        "搜索失败，请稍后重试"
                                    } else {
                                        "未找到匹配消息，可尝试更换关键词或点日历按日期跳转"
                                    }
                                })
                            })
                            .text_color(MUTED)
                            .text_size(px(12.))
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
        .child(when(
            move || date_open.get(),
            move || {
                let days_in_month = |y: i32, m: u8| -> u8 {
                    match m {
                        4 | 6 | 9 | 11 => 30,
                        2 => {
                            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                                29
                            } else {
                                28
                            }
                        }
                        _ => 31,
                    }
                };
                nsh_base::popover()
                    .anchor(date_btn)
                    .placement(Placement::Bottom)
                    .open(move || Some(date_open.get()))
                    .on_open_change(move |e: &nsh_base::PopoverEvent| {
                        if let nsh_base::PopoverEvent::OpenChange(v, _) = e {
                            date_open.set(*v);
                        }
                    })
                    .child(
                        view()
                            .bg(PANEL)
                            .border_1()
                            .border_color(DIVIDER)
                            .shadow_md()
                            .rounded_2xl()
                            .p_3()
                            .gap_2()
                            .w(px(272.))
                            .test_id("date-picker")
                            .child(heading("按日期跳转").text_size(px(14.)))
                            .child(
                                row()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(button("今天", move || jump_days_ago(0)))
                                    .child(button("昨天", move || jump_days_ago(1)))
                                    .child(button("7 天前", move || jump_days_ago(7)))
                                    .child(button("30 天前", move || jump_days_ago(30))),
                            )
                            .child(view().h(px(1.)).bg(DIVIDER))
                            .child(
                                row().justify_between().child(note("年")).child(
                                    row()
                                        .gap_1()
                                        .child(icon_btn(Icon::Minus, "上一年", move || {
                                            pick_y.update(|y| *y = (*y - 1).max(2013));
                                            let max_d = days_in_month(
                                                pick_y.get_untracked(),
                                                pick_m.get_untracked(),
                                            );
                                            pick_d.update(|d| *d = (*d).min(max_d));
                                        }))
                                        .child(
                                            text(move || format!("{}", pick_y.get()))
                                                .w(px(46.))
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::MEDIUM),
                                        )
                                        .child(icon_btn(Icon::Plus, "下一年", move || {
                                            pick_y.update(|y| *y = (*y + 1).min(init_y + 1));
                                            let max_d = days_in_month(
                                                pick_y.get_untracked(),
                                                pick_m.get_untracked(),
                                            );
                                            pick_d.update(|d| *d = (*d).min(max_d));
                                        })),
                                ),
                            )
                            .child(
                                row().justify_between().child(note("月")).child(
                                    row()
                                        .gap_1()
                                        .child(icon_btn(Icon::Minus, "上一月", move || {
                                            pick_m
                                                .update(|m| *m = if *m <= 1 { 12 } else { *m - 1 });
                                            let max_d = days_in_month(
                                                pick_y.get_untracked(),
                                                pick_m.get_untracked(),
                                            );
                                            pick_d.update(|d| *d = (*d).min(max_d));
                                        }))
                                        .child(
                                            text(move || format!("{:02}", pick_m.get()))
                                                .w(px(46.))
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::MEDIUM),
                                        )
                                        .child(icon_btn(Icon::Plus, "下一月", move || {
                                            pick_m
                                                .update(|m| *m = if *m >= 12 { 1 } else { *m + 1 });
                                            let max_d = days_in_month(
                                                pick_y.get_untracked(),
                                                pick_m.get_untracked(),
                                            );
                                            pick_d.update(|d| *d = (*d).min(max_d));
                                        })),
                                ),
                            )
                            .child(
                                row().justify_between().child(note("日")).child(
                                    row()
                                        .gap_1()
                                        .child(icon_btn(Icon::Minus, "前一天", move || {
                                            let max_d = days_in_month(
                                                pick_y.get_untracked(),
                                                pick_m.get_untracked(),
                                            );
                                            pick_d.update(|d| {
                                                *d = if *d <= 1 { max_d } else { *d - 1 }
                                            });
                                        }))
                                        .child(
                                            text(move || format!("{:02}", pick_d.get()))
                                                .w(px(46.))
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::MEDIUM),
                                        )
                                        .child(icon_btn(Icon::Plus, "后一天", move || {
                                            let max_d = days_in_month(
                                                pick_y.get_untracked(),
                                                pick_m.get_untracked(),
                                            );
                                            pick_d.update(|d| {
                                                *d = if *d >= max_d { 1 } else { *d + 1 }
                                            });
                                        })),
                                ),
                            )
                            .child(
                                btn_primary("跳转到该日期", move || {
                                    jump_date(
                                        pick_y.get_untracked(),
                                        pick_m.get_untracked(),
                                        pick_d.get_untracked(),
                                    )
                                })
                                .test_id("date-jump-confirm"),
                            ),
                    )
            },
        ))
}
