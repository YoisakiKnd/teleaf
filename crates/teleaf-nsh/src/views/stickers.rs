use super::*;
use teleaf_core::stickers::Tab;

// Only mounted, viewable cells own their tiny display buffer. Decode through
// core's two-slot queue; if full retry on its completion wake, not a timer.
fn thumbnail(b: Bridge, file: i32, path: String) -> AnyElement {
    let key = (
        file,
        80,
        80,
        teleaf_core::media::View {
            preview: true,
            ..Default::default()
        },
    );
    let source = b.tile_source(key, path);
    dynamic(move || {
        source.get().map(|src| {
            image(src)
                .object_fit(nsh_core::ResizeMode::Contain)
                .w(px(68.))
                .h(px(68.))
                .test_id(&format!("tile-{file}"))
        })
    })
    .into_element()
}

pub fn panel(b: Bridge) -> View {
    let columns = 4;
    let query = signal(String::new());
    let visible = signal(None::<(usize, usize)>);
    let search = move || b.dispatch(Cmd::SearchStickers(query.get_untracked()));
    on_key("[", move |_| b.action(Action::StickerPrevious));
    on_key("]", move |_| b.action(Action::StickerNext));
    let grid = list(
        move || b.read(D::OVERLAY, |s| s.sticker_items().len().div_ceil(columns)),
        move |at| {
            dynamic(move || {
                let index = at.index();
                b.read(D::OVERLAY, |s| {
                    let start = index * columns;
                    row().gap(px(0.)).py_1().children(
                        s.sticker_items()
                            .iter()
                            .enumerate()
                            .skip(start)
                            .take(columns)
                            .map(|(index, item)| {
                                let gif = item.is_animation;
                                let label = if gif {
                                    format!("GIF {} · {}s", index + 1, item.duration)
                                } else if item.emoji.is_empty() {
                                    format!("#{}", index + 1)
                                } else {
                                    item.emoji.clone()
                                };
                                let favorite = s
                                    .store
                                    .favorite_stickers
                                    .iter()
                                    .any(|other| other.file_id == item.file_id);
                                let toggle = move || b.dispatch(Cmd::ToggleStickerFavorite(index));
                                let mut send = view()
                                    .w(percentage(1. / columns as f32))
                                    .h(px(68.))
                                    .rounded_lg()
                                    .hover(|s| s.bg(FIELD))
                                    .items_center()
                                    .justify_center()
                                    .on_press(move || b.dispatch(Cmd::SendSticker { index }))
                                    .on_context_menu(
                                        move |_: &nsh_core::element::ContextMenuEvent| toggle(),
                                    )
                                    .on_long_press(toggle)
                                    .tooltip(
                                        note(if gif {
                                            "移除 GIF"
                                        } else if favorite {
                                            "取消收藏"
                                        } else {
                                            "收藏"
                                        })
                                        .bg(PANEL)
                                        .p_2(),
                                    )
                                    .test_id(&format!("sticker-{index}"));
                                if let Some(path) = item.preview.path.clone() {
                                    let file = item.preview.file_id;
                                    send = send.child(when(
                                        move || {
                                            !b.tiles_paused.get()
                                                && visible.get().is_some_and(|(a, z)| {
                                                    (a..=z).contains(&(index / columns))
                                                })
                                        },
                                        move || thumbnail(b, file, path.clone()),
                                    ));
                                }
                                if item.preview.path.is_none() {
                                    send = send.child(note(label));
                                }
                                send
                            }),
                    )
                })
            })
        },
    )
    .estimated_item_size(px(76.))
    .flex_1()
    .test_id("sticker-grid")
    .empty(
        note("暂无贴纸或动图 · 右键任意贴纸可加入收藏")
            .py_6()
            .self_center(),
    )
    .on_viewable_items_change(move |v: &ViewableItems| {
        visible.set(v.viewable);
        let (top, rows) = v.viewable.map_or((0, 0), |(l, r)| (l, r + 1 - l));
        b.dispatch(Cmd::ReportStickerViewport { top, columns, rows });
    });
    view()
        .flex_1()
        .gap_1()
        .test_id("stickers")
        .child(
            row()
                .mt_1()
                .gap_1()
                .child(
                    field("搜索贴纸或表情")
                        .rounded_full()
                        .min_w(px(0.))
                        .test_id("sticker-query")
                        .flex_1()
                        .max_length(256)
                        .on_change(move |v: &str| query.set(v.into()))
                        .on_submit(move |_: &str| search()),
                )
                .child(button("查找", search).rounded_full())
                .child(cancel(b).rounded_full()),
        )
        .child(when(
            move || b.read(D::OVERLAY, |s| s.sticker_panel.tab != Tab::Gifs),
            move || {
                scroll()
                    .horizontal()
                    .h(|| px(if window().width.0 < COMPACT { 44. } else { 34. }))
                    .flex_none()
                    .child(dynamic(move || {
                        b.read(D::OVERLAY, |s| {
                            let tab = s.sticker_panel.tab;
                            let mut tabs = row().gap_1();
                            if matches!(tab, Tab::Set(_)) {
                                tabs = tabs.child(button("查看贴纸包", move || {
                                    b.dispatch(Cmd::InspectStickerSet)
                                }));
                            }
                            tabs.children(
                                s.sticker_tabs()
                                    .into_iter()
                                    .filter(|(t, _)| *t != Tab::Gifs)
                                    .map(|(key, label)| {
                                        chip(&label, key == tab, move || {
                                            b.dispatch(Cmd::SelectStickerTab(key))
                                        })
                                        .rounded_full()
                                    }),
                            )
                        })
                    }))
            },
        ))
        .child(grid)
}
