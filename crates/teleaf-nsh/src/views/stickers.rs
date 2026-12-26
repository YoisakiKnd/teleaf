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

// Only the current visible cell owns the preview. Keep its poster mounted
// while the detail downloads and while the player swaps frames.
fn animation_tile(b: Bridge, index: usize, file: i32, cell: View, poster: View) -> View {
    let hover = signal(false);
    effect(move || {
        if hover.get() {
            set_timeout(std::time::Duration::from_millis(100), move || {
                if hover.get_untracked() && !b.tiles_paused.get_untracked() {
                    b.dispatch(Cmd::PreviewSticker { index, file });
                }
            });
        }
    });
    let rejected = signal(None::<String>);
    let active = computed(move || {
        if b.tiles_paused.get() {
            return (false, None);
        }
        b.watch(D::OVERLAY);
        b.media(|engine| {
            let s = engine.state();
            if s.sticker_cursor != index
                || !s
                    .visible_sticker_animation()
                    .is_some_and(|d| d.file_id == file && d.path.is_some())
            {
                return (false, None);
            }
            let native = engine
                .native_animation_video()
                .filter(|(id, path)| {
                    *id == file && SYSTEM_VIDEO && rejected.with(|p| p.as_deref() != Some(*path))
                })
                .map(|(_, path)| path.to_owned());
            (engine.animation_frame_index().is_some(), native)
        })
    });
    cell.on_mouse_enter(move |_: &MouseEvent| hover.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hover.set(false))
        .child(poster.opacity(move || if active.get().0 { 0.0_f32 } else { 1.0_f32 }))
        .child(when(
            move || active.get().0,
            move || {
                media_viewer::animated_pixels(b, None, nsh_core::ResizeMode::Contain)
                    .absolute()
                    .inset_0()
                    .pointer_events(PointerEvents::None)
                    .test_id(&format!("tile-animation-{file}"))
            },
        ))
        .child(dynamic(move || {
            let path = active.get().1?;
            Some(
                view()
                    .absolute()
                    .inset_0()
                    .pointer_events(PointerEvents::None)
                    .child(
                        nsh_core::element::video(path.clone())
                            .muted(true)
                            .repeat(true)
                            .controls(false)
                            .w_full()
                            .h_full()
                            .on_error(move |_: &str| rejected.set(Some(path.clone()))),
                    ),
            )
        }))
}

// A pack sheet is read-only until the user presses the install/remove button.
// In particular, tapping a sticker must never invoke the picker's send action.
fn pack_cell(
    b: Bridge,
    index: impl Fn() -> usize + Copy + 'static,
    zoom: Signal<Option<usize>>,
    large: bool,
) -> AnyElement {
    let cell = computed(move || {
        let i = index();
        b.read(D::OVERLAY, |s| {
            s.sticker_pack()?;
            let item = s.sticker_items().get(i)?;
            let preview = &item.preview;
            let animated = preview.kind == teleaf_core::store::MediaKind::Animation;
            let render = animated
                && (preview.file_id <= 0
                    || (preview.path.is_none()
                        && preview
                            .detail
                            .as_ref()
                            .is_some_and(|d| d.builtin_animation && d.path.is_some())));
            let (file, path) = if render {
                preview.detail_file()
            } else {
                (preview.file_id, preview.path.as_deref())
            };
            Some((
                i,
                item.file_id,
                animated,
                render,
                file,
                path.map(str::to_owned),
                item.emoji.clone(),
            ))
        })
    });
    dynamic(move || {
        let (i, id, animated, render, file, path, emoji) = cell.get()?;
        let name = if large {
            "pack-expanded".to_owned()
        } else {
            format!("pack-sticker-{i}")
        };
        let tile = view()
            .label(format!("贴纸 {} {emoji}", i + 1))
            .w_full()
            .h_full()
            .rounded_xl()
            .items_center()
            .justify_center()
            .hover(|s| s.bg(SURFACE_HOVER))
            .on_press(move || {
                if large {
                    zoom.set(None);
                } else {
                    b.dispatch(Cmd::PreviewSticker { index: i, file: id });
                    zoom.set(Some(i));
                }
            })
            .test_id(&name);
        let mut poster = view()
            .w_full()
            .h_full()
            .p_1()
            .items_center()
            .justify_center()
            .pointer_events(PointerEvents::None);
        if let Some(path) = path.filter(|_| file > 0) {
            let side = if large && !render { 320 } else { 160 };
            let key = (
                file,
                side,
                side,
                teleaf_core::media::View {
                    preview: true,
                    sticker_poster: render,
                    ..Default::default()
                },
            );
            let source = b.tile_source(key, path);
            poster = poster.child(dynamic(move || {
                source.get().map(|src| {
                    image(src)
                        .object_fit(nsh_core::ResizeMode::Contain)
                        .w_full()
                        .h_full()
                        .test_id(&format!(
                            "{}-{id}",
                            if large { "pack-zoom" } else { "pack-pixels" }
                        ))
                })
            }));
        } else {
            poster = poster
                .opacity(0.4)
                .child(icon_sized(Icon::Smile, 28., MUTED));
        }
        Some(if animated {
            animation_tile(b, i, id, tile, poster)
        } else {
            tile.child(poster)
        })
    })
    .into_element()
}

pub fn pack(b: Bridge, set: i64, installed: bool) -> View {
    let visible = signal(None::<(usize, usize)>);
    let zoom = signal(None::<usize>);
    let columns = if available_width() < 460. { 4 } else { 5 };
    let count = computed(move || b.read(D::OVERLAY, |s| s.sticker_items().len()));
    let grid = list(
        move || count.get().div_ceil(columns),
        move |at| {
            row().h(px(92.)).children((0..columns).map(move |col| {
                view().flex_1().min_w(px(0.)).h_full().child(when(
                    move || {
                        visible
                            .get()
                            .is_some_and(|(first, last)| (first..=last).contains(&at.index()))
                    },
                    move || pack_cell(b, move || at.index() * columns + col, zoom, false),
                ))
            }))
        },
    )
    .estimated_item_size(px(92.))
    .flex_1()
    .test_id("pack-grid")
    .empty(note("暂无可预览的贴纸").py_6().self_center())
    .on_viewable_items_change(move |v: &ViewableItems| {
        visible.set(v.viewable);
        let (top, rows) = v.viewable.map_or((0, 0), |(a, z)| (a, z - a + 1));
        b.dispatch(Cmd::ReportStickerViewport { top, columns, rows });
    });
    let toggle = move || {
        if b.read(D::default(), |s| s.sticker_pack()) == Some((set, installed)) {
            b.action(Action::Choose(0));
        }
    };
    view()
        .flex_1()
        .gap_2()
        .test_id("sticker-pack")
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .child(grid)
                .child(dynamic(move || {
                    let i = zoom.get()?;
                    Some(
                        view()
                            .absolute()
                            .inset_0()
                            .bg(PANEL)
                            .items_center()
                            .justify_center()
                            .test_id("pack-detail")
                            .on_press(move || zoom.set(None))
                            .child(
                                view()
                                    .w(px(256.))
                                    .max_w(percentage(1.))
                                    .h(px(256.))
                                    .max_h(percentage(1.))
                                    .child(pack_cell(b, move || i, zoom, true)),
                            ),
                    )
                })),
        )
        .child(dynamic(move || {
            let action = if zoom.get().is_some() {
                button("返回贴纸包", move || zoom.set(None)).test_id("pack-back")
            } else if installed {
                btn_danger("移除贴纸包", toggle).test_id("pack-toggle")
            } else {
                btn_primary("添加贴纸包", toggle).test_id("pack-toggle")
            };
            action.h(px(42.)).flex_none().rounded_xl()
        }))
}

pub fn panel(b: Bridge) -> View {
    let columns = 4;
    let query = signal(String::new());
    let visible = signal(None::<(usize, usize)>);
    let search = move || b.dispatch(Cmd::SearchStickers(query.get_untracked()));
    on_key("[", move |_| b.action(Action::StickerPrevious));
    on_key("]", move |_| b.action(Action::StickerNext));
    // File progress and unrelated overlay events must not recreate the grid
    // or discard already displayed images. Each slot observes its own identity.
    let count = computed(move || b.read(D::OVERLAY, |s| s.sticker_items().len().div_ceil(columns)));
    let grid = list(
        move || count.get(),
        move |at| {
            row()
                .gap(px(0.))
                .py_1()
                .children((0..columns).map(move |column| {
                    let cell = computed(move || {
                        let index = at.index() * columns + column;
                        b.read(D::OVERLAY, |s| {
                            let item = s.sticker_items().get(index)?;
                            let favorite = s
                                .store
                                .favorite_stickers
                                .iter()
                                .any(|other| other.file_id == item.file_id);
                            // The detail path changes independently from the poster.
                            let mut item = item.clone();
                            item.preview.detail = None;
                            Some((index, item, favorite))
                        })
                    });
                    dynamic(move || {
                        let (index, item, favorite) = cell.get()?;
                        let gif = item.is_animation;
                        let label = if gif {
                            format!("GIF {} · {}s", index + 1, item.duration)
                        } else if item.emoji.is_empty() {
                            format!("#{}", index + 1)
                        } else {
                            item.emoji.clone()
                        };
                        let toggle = move || b.dispatch(Cmd::ToggleStickerFavorite(index));
                        let mut send = view()
                            .w(percentage(1. / columns as f32))
                            .h(px(68.))
                            .rounded_lg()
                            .hover(|s| s.bg(FIELD))
                            .items_center()
                            .justify_center()
                            .on_press(move || b.dispatch(Cmd::SendSticker { index }))
                            .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| {
                                toggle()
                            })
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
                        let mut poster = view().items_center().justify_center();
                        if let Some(path) = item.preview.path.clone() {
                            let file = item.preview.file_id;
                            poster = poster.child(when(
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
                            poster = poster.child(note(label));
                        }
                        send = if item.preview.kind == teleaf_core::store::MediaKind::Animation {
                            animation_tile(b, index, item.file_id, send, poster)
                        } else {
                            send.child(poster)
                        };
                        Some(send)
                    })
                }))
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
    let tabs = computed(move || b.read(D::OVERLAY, |s| (s.sticker_panel.tab, s.sticker_tabs())));
    let desktop = use_context::<DesktopWindow>().is_some();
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
                        .value(move || query.get())
                        .on_change(move |v: &str| query.set(v.into()))
                        .on_submit(move |_: &str| search()),
                )
                .child(when(
                    move || !query.get().is_empty(),
                    move || {
                        icon_btn(Icon::Close, "清除搜索", move || {
                            query.set(String::new());
                            b.dispatch(Cmd::SearchStickers(String::new()));
                        })
                        .test_id("clear-sticker-query")
                    },
                ))
                .child(icon_btn(Icon::Search, "查找贴纸", search).test_id("sticker-search")),
        )
        .child(when(
            move || b.read(D::OVERLAY, |s| s.sticker_panel.tab != Tab::Gifs),
            move || {
                scroll()
                    .horizontal()
                    .h(move || px(if touch_compact(desktop) { 44. } else { 34. }))
                    .flex_none()
                    .child(dynamic(move || {
                        let (tab, options) = tabs.get();
                        let mut tabs = row().gap_1();
                        if matches!(tab, Tab::Set(_)) {
                            tabs = tabs.child(button("查看贴纸包", move || {
                                b.dispatch(Cmd::InspectStickerSet)
                            }));
                        }
                        tabs.children(options.into_iter().filter(|(t, _)| *t != Tab::Gifs).map(
                            |(key, label)| {
                                chip(&label, key == tab, move || {
                                    b.dispatch(Cmd::SelectStickerTab(key))
                                })
                                .rounded_full()
                            },
                        ))
                    }))
            },
        ))
        .child(grid)
}
