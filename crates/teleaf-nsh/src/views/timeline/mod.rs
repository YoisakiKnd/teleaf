use super::*;
use teleaf_core::{
    CoreState, InputMode,
    store::{EntityKind as Kind, MediaKind, MediaRef, Message, Sending},
};

mod bubble;
mod media;
mod poll;
mod rich;
use bubble::{message, select};
#[cfg(test)]
pub(crate) use media::fit_media_box;
pub(crate) use rich::clean_body;

// Indices only. Consecutive album members share one virtual list cell.
fn groups(messages: &[Message]) -> Vec<(usize, usize)> {
    let mut rows = Vec::new();
    let mut start = 0;
    while start < messages.len() {
        let mut end = start + 1;
        while end < messages.len() && end - start < 10 && messages[start].same_album(&messages[end])
        {
            end += 1;
        }
        rows.push((start, end));
        start = end;
    }
    rows
}
#[derive(Clone, Copy)]
struct VisibleTiles(Signal<Vec<i32>>);
type Range = Option<(usize, usize)>;

pub fn timeline(b: Bridge, chat: i64, hidden: Memo<bool>, selection: Memo<bool>) -> AnyElement {
    let groups = computed(move || b.read(D::TIMELINE, |s| groups(&s.store.messages)));
    let tiles = signal(Vec::new());
    provide_context(VisibleTiles(tiles));
    let hovered = signal(None);
    let senders = use_context::<avatar::Visible>().unwrap().senders;
    cleanup(move || senders.set(Vec::new()));
    let viewport = signal(None::<(usize, usize)>);
    let range = computed(move || if hidden.get() { None } else { viewport.get() });
    let jump = signal(None::<i64>);
    let handle = element_ref();
    let rows = list(
        move || groups.with(|v| v.len()),
        move |at| {
            dynamic(move || {
                let index = at.index();
                let bounds = groups.with(|v| v.get(index).copied())?;
                let selecting = selection.get();
                b.read(D::TIMELINE, |s| {
                    message(b, s, bounds, index, range, selecting, hovered)
                })
            })
        },
    )
    .key_at(move |i| {
        let index = groups.with(|v| v.get(i).copied())?.0;
        b.read(D::TIMELINE, |s| s.store.messages.get(index).map(|m| m.id))
    })
    .alignment(ListAlignment::Bottom)
    .follow_end(px(64.))
    .estimated_item_size(px(122.))
    .element_ref(&handle)
    .test_id("timeline")
    .flex_1()
    .empty(
        view()
            .px_4()
            .py_2()
            .rounded_full()
            .bg(PILL_BG)
            .self_center()
            .child(
                text(move || {
                    b.read(D::TIMELINE, |s| {
                        if s.history_loading {
                            "正在加载消息…"
                        } else {
                            "暂无消息"
                        }
                    })
                })
                .text_size(px(12.5))
                .text_color(PILL_INK),
            ),
    )
    .on_viewable_items_change(move |v: &ViewableItems| viewport.set(v.viewable))
    .load_more_at_start_threshold(0.45)
    .on_load_more_at_start(move || {
        if !hidden.get_untracked()
            && b.read(D::default(), |s| {
                !s.history_loading
                    && !s.store.history_exhausted
                    && s.store.active_chat == Some(chat)
            })
        {
            b.dispatch(Cmd::LoadOlderHistory);
        }
    })
    .load_more_threshold(0.4)
    .on_load_more(move || {
        if !hidden.get_untracked()
            && b.read(D::default(), |s| {
                s.store.context_window && !s.history_loading && s.store.active_chat == Some(chat)
            })
        {
            b.dispatch(Cmd::LoadNewerHistory);
        }
    });
    effect(move || {
        if hidden.get() {
            return;
        }
        let visible = range.get().and_then(|(a, z)| {
            groups.with(|v| Some((v.get(a)?.0, v.get(z.min(v.len().saturating_sub(1)))?.1)))
        });
        let Some((ids, files, avatars)) = b.read(D::TIMELINE, |s| {
            if s.store.active_chat != Some(chat) {
                return None;
            }
            let mut ids = Vec::new();
            let mut files = Vec::new();
            let mut avatars = Vec::new();
            if let Some((first, end)) = visible {
                for m in s.store.messages.iter().take(end).skip(first) {
                    if !m.outgoing
                        && s.store.chat(chat).is_some_and(|c| {
                            !c.is_channel
                                && !matches!(c.peer, Some(teleaf_core::store::ChatPeer::Private(_)))
                        })
                        && let Some(file) =
                            m.sender.and_then(|sender| s.store.sender_avatar(sender))
                    {
                        avatars.push(file.file_id);
                    }
                    ids.push(m.id);
                    if let Some(media) = &m.media
                        && media.kind.is_inline_image()
                        && !files.contains(&media.file_id)
                    {
                        files.push(media.file_id);
                    }
                }
            }
            Some((ids, files, avatars))
        }) else {
            return;
        };
        senders.set(avatars);
        tiles.set(files.iter().take(10).copied().collect());
        b.dispatch(Cmd::ReportVisibleMedia(files));
        b.dispatch(Cmd::ReportVisibleMessages(ids));
    });
    let first_anchor = stored(true);
    let reveal = computed(move || {
        b.read(D::TIMELINE, |s| {
            (s.reveal_message && !s.show_search)
                .then_some((s.selected_message, s.timeline_generation))
        })
    });
    effect(move || {
        if let Some((Some(id), _)) = reveal.get() {
            jump.set(Some(id));
            b.dispatch(Cmd::AcknowledgeReveal(id));
        }
    });
    effect(move || {
        let target = jump.get();
        let pos = b.read(D::TIMELINE, |s| {
            let id = target.or_else(|| first_anchor.get().then_some(s.timeline_anchor?.0))?;
            s.store.messages.iter().position(|m| m.id == id)
        });
        if let Some(index) = pos {
            first_anchor.replace(false);
            let row = groups.with(|v| v.partition_point(|(_, end)| *end <= index));
            handle.scroll_to_index(row as u32, percentage(0.45), px(0.), false);
            jump.set(None);
        }
    });
    view()
        .flex_1()
        .child(dynamic(move || {
            b.read(D::TIMELINE | D::CHAT_INFO, |s| {
                if s.collapsed_pin_chat == Some(chat) {
                    return None;
                }
                let pin = s.store.chat(chat)?.pinned_message.as_ref()?;
                let id = pin.id;
                Some(
                    row()
                        .px_3()
                        .py_2()
                        .bg(PANEL)
                        .border_b_1()
                        .border_b_color(DIVIDER)
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .border_l(px(3.))
                                .border_l_color(BRAND)
                                .pl_2()
                                .on_press(move || {
                                    b.dispatch(Cmd::JumpToPinned);
                                    jump.set(Some(id));
                                })
                                .child(
                                    text("置顶消息")
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ACCENT),
                                )
                                .child(note(&pin.excerpt).truncate().text_color(INK)),
                        )
                        .child(button("收起", move || b.action(Action::DismissPinBanner))),
                )
            })
        }))
        .child(
            view()
                .flex_1()
                .w_full()
                .max_w(px(760.))
                .self_center()
                .child(rows),
        )
        .child(when(
            move || b.read(D::TIMELINE, |s| s.quote_back.is_some()),
            move || {
                button("↩ 返回原位置", move || {
                    b.dispatch(Cmd::ReturnFromQuote)
                })
                .shadow_sm()
                .border_1()
                .border_color(DIVIDER)
                .bg(PANEL)
                .absolute()
                .right(px(16.))
                .bottom(px(64.))
            },
        ))
        .child(when(
            move || {
                let visible = range.get();
                b.read(D::TIMELINE, |s| s.store.context_window)
                    || visible.is_some_and(|(_, end)| end + 1 < groups.with(|v| v.len()))
            },
            move || {
                view()
                    .w(px(38.))
                    .h(px(38.))
                    .rounded_full()
                    .bg(PANEL)
                    .border_1()
                    .border_color(DIVIDER)
                    .shadow_sm()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(SURFACE_HOVER))
                    .absolute()
                    .right(px(16.))
                    .bottom(px(16.))
                    .on_press(move || {
                        first_anchor.replace(false);
                        jump.set(None);
                        b.dispatch(Cmd::ScrollToBottom);
                        handle.scroll_to_end(false);
                    })
                    .child(icon(Icon::Down, MUTED))
                    .child(dynamic(move || {
                        b.read(D::TIMELINE, |s| {
                            (s.pending_messages > 0).then(|| {
                                view()
                                    .min_w(px(18.))
                                    .h(px(18.))
                                    .px_1()
                                    .rounded_full()
                                    .bg(BRAND)
                                    .items_center()
                                    .justify_center()
                                    .absolute()
                                    .top(px(-6.))
                                    .child(
                                        text(s.pending_messages.to_string())
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(ON_BRAND),
                                    )
                            })
                        })
                    }))
                    .test_id("latest")
            },
        ))
        .into_element()
}
