use super::*;
use teleaf_core::{
    CoreState, InputMode,
    store::{EntityKind as Kind, MediaKind, MediaRef, Message, Sending},
};

mod bubble;
mod media;
mod poll;
mod rich;
mod voice;
use bubble::{message, select};
#[cfg(test)]
pub(crate) use media::fit_media_box;
pub(crate) use rich::{clean_body, preview};

/// Search displays the kind as a badge; shared media uses it as a fallback
/// title. Never infer a kind by trimming brackets from user-authored text.
pub(super) fn result_preview(m: &Message, limit: usize) -> (Option<&'static str>, Option<String>) {
    use teleaf_core::store::Detail;
    let extras = m.info.extras();
    let kind = m.media.as_ref().map(|med| match med.kind {
        MediaKind::Photo => "图片",
        MediaKind::Sticker => "贴纸",
        MediaKind::Animation if media::is_sticker(m, med) => "贴纸",
        MediaKind::Animation => "GIF",
        MediaKind::Voice => "语音",
        MediaKind::Audio => "音乐",
        MediaKind::Video => "视频",
        MediaKind::VideoNote => "圆形视频",
        MediaKind::Document => "文件",
    });
    // Uncaptioned round videos also have a synthetic body, but no caption offset.
    if let Some((_, base)) = clean_body(m)
        && (m.media.is_none() || m.info.caption_start.is_some() || m.info.text_message)
    {
        return (kind, Some(m.snippet(base, limit)));
    }
    if extras.self_destructing || extras.media_spoiler {
        return (kind.or(Some("媒体")), None);
    }
    if let Some(poll) = m.poll() {
        return (
            Some(if poll.is_quiz { "测验" } else { "投票" }),
            Some(poll.question.chars().take(limit).collect()),
        );
    }
    match extras.detail.as_deref() {
        Some(Detail::Contact { name, .. }) => (Some("联系人"), Some(name.clone())),
        Some(Detail::Location { title, .. }) => (Some("位置"), Some(title.clone())),
        Some(Detail::Call { reason, .. }) => (
            Some(if m.outgoing { "去电" } else { "来电" }),
            Some((*reason).into()),
        ),
        Some(Detail::Dice { .. }) => (None, Some(m.snippet(0, limit))),
        _ => (
            kind,
            extras
                .media_meta
                .as_ref()
                .map(|meta| meta.file_name.clone()),
        ),
    }
}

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
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HighlightMode {
    Off,
    Keyboard,
    Flash(i64),
}

#[derive(Clone, Copy)]
pub(crate) struct MessageHighlight(pub(crate) Signal<HighlightMode>);

#[derive(Clone, Copy)]
pub(crate) struct VideoPlayer(pub(crate) Signal<Option<Playback>>);
#[derive(Clone, PartialEq)]
pub(crate) struct Playback {
    pub(crate) id: i64,
    pub(crate) file: i32,
    pub(crate) path: String,
    pub(crate) seconds: u32,
}
type Range = Option<(usize, usize)>;

fn current_playback(
    b: Bridge,
    chat: i64,
    kinds: &'static [MediaKind],
    selected: Signal<Option<Playback>>,
    blocked: Memo<bool>,
) -> Memo<Option<Playback>> {
    let current = computed(move || {
        let source = selected.get()?;
        let valid = !blocked.get()
            && b.read(D::ACTIVE_CHAT | D::FILES | D::TIMELINE, |s| {
                kinds.iter().any(|&k| {
                    s.playback_path(chat, source.id, source.file, k) == Some(source.path.as_str())
                })
            });
        valid.then_some(source)
    });
    // Drop stale requests too: restoring focus or redownloading the same file
    // must not start playback without a new gesture.
    effect(move || {
        if selected.with(Option::is_some) && current.with(Option::is_none) {
            selected.set(None);
        }
    });
    current
}

pub fn timeline(b: Bridge, chat: i64, hidden: Memo<bool>, selection: Memo<bool>) -> AnyElement {
    let groups = computed(move || b.read(D::TIMELINE, |s| groups(&s.store.messages)));
    let highlight = use_context::<MessageHighlight>().unwrap_or_else(|| {
        let h = MessageHighlight(signal(HighlightMode::Off));
        provide_context(h);
        h
    });
    cleanup(move || highlight.0.set(HighlightMode::Off));
    let player = use_context::<VideoPlayer>().unwrap_or_else(|| {
        let p = VideoPlayer(signal(None));
        provide_context(p);
        p
    });
    cleanup(move || player.0.set(None));
    let blocked = computed(move || {
        hidden.get() || !b.read(D::MEDIA_READY | D::ACTIVE_CHAT, |s| s.window_focused)
    });
    let video = current_playback(
        b,
        chat,
        &[MediaKind::Video, MediaKind::VideoNote],
        player.0,
        blocked,
    );
    let voice = voice::install(
        b,
        chat,
        computed(move || blocked.get() || video.with(Option::is_some)),
    );
    let hovered = signal(None);
    effect(move || {
        if let Some(id) = hovered.get()
            && !selection.get()
            && !blocked.get()
        {
            set_timeout(std::time::Duration::from_millis(70), move || {
                if hovered.get_untracked() == Some(id)
                    && !selection.get_untracked()
                    && !blocked.get_untracked()
                    && b.read(D::default(), |s| s.store.active_chat == Some(chat))
                {
                    b.dispatch(Cmd::PrepareTextSelection(id));
                }
            });
        }
    });
    let senders = use_context::<avatar::Visible>().unwrap().senders;
    cleanup(move || senders.set(Vec::new()));
    let viewport = signal(None::<(usize, usize)>);
    let range = computed(move || if hidden.get() { None } else { viewport.get() });
    let jump = signal(None::<i64>);
    let handle = element_ref();
    let rows = list(
        move || groups.with(|v| v.len()),
        move |at| {
            let content = computed(move || {
                let index = at.index();
                let bounds = groups.with(|v| v.get(index).copied())?;
                b.read(D::TIMELINE, |s| bubble::snapshot(s, bounds, index))
            });
            dynamic(move || {
                let selecting = selection.get();
                content.with(|data| message(b, data.as_ref()?, range, selecting, hovered))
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
            let mut emoji = Vec::new();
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
                    let entities = &m.info.extras().entities;
                    for entity in entities {
                        if emoji.len() >= 24 {
                            break;
                        }
                        if let Kind::CustomEmoji(id) = entity.kind
                            && let Some(file) = s.store.emoji_thumbnail(id)
                            && !emoji.contains(&file)
                            && (s.revealed_spoilers.contains(&m.id)
                                || !entities.iter().any(|e| {
                                    matches!(e.kind, Kind::Spoiler)
                                        && e.start < entity.end
                                        && e.end > entity.start
                                }))
                        {
                            emoji.push(file);
                        }
                    }
                    ids.push(m.id);
                    if !s.media_hidden(m)
                        && let Some(media) = &m.media
                        && let Some(file) = media.timeline_id()
                        && !files.contains(&file)
                    {
                        files.push(file);
                    }
                }
            }
            avatars.extend(emoji);
            Some((ids, files, avatars))
        }) else {
            return;
        };
        senders.set(avatars);
        b.dispatch(Cmd::ReportVisibleMedia(files));
        b.dispatch(Cmd::ReportVisibleMessages(ids));
    });
    let first_anchor = stored(true);
    let reveal = computed(move || {
        b.read(D::TIMELINE, |s| {
            s.reveal_message
                .then_some((s.selected_message, s.timeline_generation))
        })
    });
    effect(move || {
        if let Some((Some(id), _)) = reveal.get() {
            jump.set(Some(id));
            highlight.0.set(HighlightMode::Flash(id));
            set_timeout(std::time::Duration::from_millis(1600), move || {
                if highlight.0.get_untracked() == HighlightMode::Flash(id) {
                    highlight.0.set(HighlightMode::Off);
                }
            });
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
                        .child(
                            icon_btn(Icon::List, "全部置顶消息", move || {
                                b.dispatch(Cmd::SearchChat {
                                    query: String::new(),
                                    filter: teleaf_core::parity::MediaFilter::Pinned,
                                })
                            })
                            .label("全部置顶")
                            .test_id("all-pins"),
                        )
                        .child(
                            icon_btn(Icon::Close, "收起置顶横幅", move || {
                                b.action(Action::DismissPinBanner)
                            })
                            .label("收起")
                            .test_id("dismiss-pin"),
                        ),
                )
            })
        }))
        .child(voice.bar(b, jump))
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
                button("返回原位置", move || b.dispatch(Cmd::ReturnFromQuote))
                    .role(AccessibilityRole::Button)
                    .test_id("return-from-quote")
                    .flex_row_reverse()
                    .gap_1()
                    .child(icon_sized(Icon::Reply, 16., ACCENT))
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
        .child(dynamic(move || {
            Some(media::player(b, player, video.get()?))
        }))
        .into_element()
}
