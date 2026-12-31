use super::*;
use teleaf_core::parity::MediaFilter;
use teleaf_core::store::Detail;

/// Extracts the clean GUI text/caption of a message, stripping TUI-only media
/// prefixes like `"[图片] "` or `"[贴纸] 👋"` and omitting synthetic strings for
/// messages rendered as rich visual `Detail` cards. Returns `(slice, byte_offset)`.
pub(crate) fn clean_body(m: &Message) -> Option<(&str, usize)> {
    if m.poll().is_some() || m.info.media_placeholder {
        return None;
    }
    if matches!(
        m.info.extras().detail.as_deref(),
        Some(
            Detail::Location { .. }
                | Detail::Contact { .. }
                | Detail::Call { .. }
                | Detail::Dice { .. }
        )
    ) {
        return None;
    }
    if m.media
        .as_ref()
        .is_some_and(|med| media::is_sticker(m, med))
    {
        return None;
    }
    if let Some(start) = m.info.caption_start {
        let slice = m.text.get(start..)?;
        return (!slice.is_empty()).then_some((slice, start));
    }
    (!m.text.is_empty()).then_some((&m.text, 0))
}

/// Finds non-overlapping case-insensitive char-aligned byte ranges of `needle` in `haystack`.
pub(crate) fn keyword_ranges(haystack: &str, needle: &str) -> Vec<(usize, usize)> {
    let q = needle.trim();
    if q.is_empty() || q.starts_with("/date ") {
        return Vec::new();
    }
    let needle_chars: Vec<char> = q.chars().flat_map(char::to_lowercase).collect();
    if needle_chars.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = haystack.char_indices().collect();
    let mut hits = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let mut h_idx = i;
        let mut n_idx = 0;
        let mut matched = true;
        while n_idx < needle_chars.len() {
            let Some(&(_, ch)) = chars.get(h_idx) else {
                matched = false;
                break;
            };
            for lc in ch.to_lowercase() {
                if needle_chars.get(n_idx) != Some(&lc) {
                    matched = false;
                    break;
                }
                n_idx += 1;
            }
            if !matched {
                break;
            }
            h_idx += 1;
        }
        if matched && h_idx > i {
            let start = chars[i].0;
            let end = chars.get(h_idx).map_or(haystack.len(), |&(pos, _)| pos);
            hits.push((start, end));
            i = h_idx;
        } else {
            i += 1;
        }
    }
    hits
}

use std::ops::Range as Bytes;
use teleaf_core::store::{LinkItem, TextEntity};

pub(super) fn block(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Pre(_) | Kind::BlockQuote | Kind::ExpandableBlockQuote
    )
}

// Preserve the original byte positions, including the media prefix. Only
// consume a line break where a block's own layout already supplies it.
fn sections(m: &Message, base: usize) -> Vec<(Bytes<usize>, Option<usize>)> {
    let mut blocks: Vec<_> = m
        .info
        .extras()
        .entities
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            block(&e.kind)
                && e.start >= base
                && e.start < e.end
                && m.text.get(e.start..e.end).is_some()
        })
        .collect();
    blocks.sort_by_key(|(_, e)| (e.start, std::cmp::Reverse(e.end)));
    let mut sections = Vec::new();
    let mut cursor = base;
    for (idx, e) in blocks {
        if e.start < cursor {
            continue;
        }
        let gap = &m.text[cursor..e.start];
        let gap = gap
            .strip_suffix("\r\n")
            .or_else(|| gap.strip_suffix('\n'))
            .unwrap_or(gap);
        if !gap.is_empty() {
            sections.push((cursor..cursor + gap.len(), None));
        }
        sections.push((e.start..e.end, Some(idx)));
        cursor = e.end;
        let tail = &m.text[cursor..];
        if tail.starts_with("\r\n") {
            cursor += 2;
        } else if tail.starts_with('\n') {
            cursor += 1;
        }
    }
    if cursor < m.text.len() {
        sections.push((cursor..m.text.len(), None));
    }
    sections
}

pub(crate) fn preview(b: Bridge, draft: &str) -> Option<View> {
    let m = teleaf_core::markdown::preview(draft);
    if m.info.extras().entities.is_empty() {
        return None;
    }
    rich_text(b, &m, true, "", |rt, _, _| rt)
}

pub(super) fn rich_text(
    b: Bridge,
    m: &Message,
    revealed: bool,
    highlight_query: &str,
    selectable: impl Fn(Text, i64, bool) -> Text,
) -> Option<View> {
    let (body, base) = clean_body(m)?;
    let hits = keyword_ranges(body, highlight_query)
        .into_iter()
        .map(|(s, e)| (base + s, base + e))
        .collect::<Vec<_>>();
    let id = m.id;
    let entities = &m.info.extras().entities;
    let style = Rich {
        b,
        m,
        revealed,
        hits,
        scale: use_context::<MessageScale>().expect("chat appearance"),
    };
    let mut column = view().min_w(px(0.)).gap(px(4.));
    for (part, (bytes, idx)) in sections(m, base).into_iter().enumerate() {
        let mut rt = selectable(style.runs(bytes.clone()), id, part == 0);
        let Some(idx) = idx else {
            column = column.child(rt);
            continue;
        };
        let mut panel = view().min_w(px(0.)).rounded_md().gap_1().px_2().py_1();
        match &entities[idx].kind {
            Kind::Pre(lang) => {
                let label = if lang.is_empty() {
                    "代码"
                } else {
                    lang.as_str()
                };
                let mut head = row()
                    .gap_2()
                    .child(note(label).flex_1().text_color(ACCENT).truncate());
                if id != 0
                    && (revealed
                        || !entities.iter().any(|e| {
                            matches!(e.kind, Kind::Spoiler)
                                && e.start < bytes.end
                                && bytes.start < e.end
                        }))
                {
                    head = head.child(
                        button("复制代码", move || select(b, id, Action::CopyCode(idx)))
                            .test_id(&format!("copy-code-{id}-{idx}")),
                    );
                }
                panel = panel
                    .bg(CODE_BG)
                    .test_id(&format!("code-{id}-{idx}"))
                    .child(head);
            }
            Kind::BlockQuote | Kind::ExpandableBlockQuote => {
                panel = panel
                    .bg(FIELD)
                    .border_l(px(3.))
                    .border_l_color(ACCENT)
                    .test_id(&format!("quote-{id}-{idx}"));
                if matches!(entities[idx].kind, Kind::ExpandableBlockQuote) {
                    let open = signal(false);
                    rt = rt.number_of_lines(move || if open.get() { 0u32 } else { 3 });
                    panel = panel.child(rt).child(
                        view()
                            .self_start()
                            .py_1()
                            .test_id(&format!("expand-quote-{id}-{idx}"))
                            .on_press(move || open.update(|v| *v = !*v))
                            .child(
                                text(move || {
                                    if open.get() {
                                        "收起引用"
                                    } else {
                                        "展开引用"
                                    }
                                })
                                .text_color(ACCENT)
                                .text_size(px(12.)),
                            ),
                    );
                    column = column.child(panel);
                    continue;
                }
            }
            _ => unreachable!(),
        }
        column = column.child(panel.child(rt));
    }
    if id != 0 && revealed && m.has_spoiler() {
        column = column
            .child(button("隐藏剧透", move || select(b, id, Action::ToggleSpoiler)).self_start());
    }
    Some(column)
}

struct Rich<'a> {
    b: Bridge,
    m: &'a Message,
    revealed: bool,
    hits: Vec<(usize, usize)>,
    scale: MessageScale,
}
impl Rich<'_> {
    fn runs(&self, bytes: Bytes<usize>) -> Text {
        let scale = self.scale;
        let base = |s: String| text(s).text_size(move || scale.size()).text_color(INK);
        let entities = &self.m.info.extras().entities;
        if entities.is_empty() && self.hits.is_empty() {
            return base(self.m.text[bytes].to_owned());
        }
        let mut cuts = vec![bytes.start, bytes.end];
        for (s, e) in entities
            .iter()
            .map(|e| (e.start, e.end))
            .chain(self.hits.iter().copied())
        {
            if s < e && s < bytes.end && e > bytes.start && self.m.text.get(s..e).is_some() {
                cuts.extend([s.max(bytes.start), e.min(bytes.end)]);
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut hidden = false;
        base(String::new()).children(cuts.windows(2).filter_map(|pair| {
            let (s, e) = (pair[0], pair[1]);
            let active = entities
                .iter()
                .enumerate()
                .filter(|(_, a)| a.start <= s && a.end >= e);
            let id = self.m.id;
            let b = self.b;
            let spoiler = active.clone().any(|(_, a)| matches!(a.kind, Kind::Spoiler));
            if !self.revealed && spoiler {
                if hidden {
                    return None;
                }
                hidden = true;
                return Some(
                    text("••••")
                        .bg(FIELD)
                        .text_color(MUTED)
                        .on_press(move || select(b, id, Action::ToggleSpoiler))
                        .into_element(),
                );
            }
            hidden = false;
            let mut span = text(self.m.text[s..e].to_owned());
            let mut action = None;
            for (i, entity) in active {
                span = match &entity.kind {
                    Kind::Bold => span.font_weight(FontWeight::BOLD),
                    Kind::Italic => span.italic(),
                    Kind::Underline => span.underline(),
                    Kind::Strike => span.line_through(),
                    Kind::Code | Kind::Pre(_) => {
                        if matches!(entity.kind, Kind::Code) {
                            action = Some((i, entity));
                        }
                        span.font_family(if cfg!(windows) {
                            "Consolas"
                        } else if cfg!(target_os = "macos") {
                            "Menlo"
                        } else {
                            "monospace"
                        })
                        .bg(CODE_BG)
                    }
                    Kind::Spoiler => span.bg(FIELD),
                    Kind::BlockQuote | Kind::ExpandableBlockQuote => span,
                    Kind::CustomEmoji(emoji) => {
                        if entity.start == s
                            && entity.end == e
                            && self.m.id != 0
                            && !active_link(entities, s, e)
                            && !self.hits.iter().any(|&(a, z)| a < e && z > s)
                        {
                            return Some(emoji_run(b, *emoji, &self.m.text[s..e], scale));
                        }
                        span
                    }
                    _ => {
                        action = Some((i, entity));
                        span
                    }
                }
            }
            if let Some((idx, entity)) = action {
                span = self.interactive(span, idx, entity);
            } else if spoiler && id != 0 {
                // Revealed links retain their own action; plain text toggles back.
                span = span.on_press(move || select(b, id, Action::ToggleSpoiler));
            }
            if self.hits.iter().any(|&(a, z)| a <= s && e <= z) {
                span = span
                    .bg(SEARCH_HIT_BG)
                    .text_color(SEARCH_HIT_INK)
                    .font_weight(FontWeight::SEMIBOLD);
            }
            Some(span.into_element())
        }))
    }
    fn interactive(&self, span: Text, idx: usize, entity: &TextEntity) -> Text {
        let b = self.b;
        let id = self.m.id;
        if id == 0 {
            return span;
        }
        match entity.kind {
            Kind::Code => span.on_press(move || select(b, id, Action::CopyCode(idx))),
            Kind::BotCommand => {
                let cmd = self.m.text[entity.start..entity.end].to_owned();
                span.text_color(ACCENT).on_press(move || {
                    let draft = b.read(D::default(), |s| s.draft.clone());
                    b.dispatch(Cmd::SetDraft(format!("{cmd} {draft}")));
                })
            }
            Kind::MediaTimestamp(seconds) => {
                let reply = self.m.info.extras().reply.as_ref().map(|r| r.message_id);
                let player = use_context::<VideoPlayer>().unwrap();
                span.text_color(ACCENT).underline().on_press(move || {
                    let video = b.read(D::default(), |s| {
                        [Some(id), reply].into_iter().flatten().find_map(|target| {
                            let m = s
                                .store
                                .messages
                                .iter()
                                .find(|m| m.id == target && !s.media_hidden(m))?;
                            let media = m.media.as_ref().filter(|m| {
                                matches!(m.kind, MediaKind::Video | MediaKind::VideoNote)
                            })?;
                            let (file, path) = media.detail_file();
                            Some((target, file, path.map(str::to_owned)))
                        })
                    });
                    match video {
                        Some((id, file, Some(path))) if SYSTEM_VIDEO || cfg!(test) => {
                            player.0.set(Some(Playback {
                                id,
                                file,
                                path,
                                seconds,
                            }))
                        }
                        Some((id, _, Some(_))) => select(b, id, Action::OpenExternal),
                        Some((_, file, None)) => b.dispatch(Cmd::RequestFileDownload(file)),
                        None => b.error.set(Some("找不到对应视频".into())),
                    }
                })
            }
            _ => match entity.link(&self.m.text) {
                Some(LinkItem::Url(url)) => span
                    .text_color(ACCENT)
                    .underline()
                    .on_press(move || b.dispatch(Cmd::OpenUrl(url.clone()))),
                Some(LinkItem::Mention(name)) => span
                    .text_color(ACCENT)
                    .on_press(move || b.dispatch(Cmd::OpenMention(name.clone()))),
                Some(LinkItem::Tag(query)) => span.text_color(ACCENT).on_press(move || {
                    b.dispatch(Cmd::SearchChat {
                        query: query.clone(),
                        filter: MediaFilter::All,
                    })
                }),
                _ => span,
            },
        }
    }
}

fn active_link(entities: &[TextEntity], start: usize, end: usize) -> bool {
    entities.iter().any(|e| {
        e.start <= start
            && e.end >= end
            && matches!(
                e.kind,
                Kind::Url
                    | Kind::TextUrl(_)
                    | Kind::Mention
                    | Kind::MentionName(_)
                    | Kind::BotCommand
                    | Kind::Hashtag
                    | Kind::Cashtag
            )
    })
}

fn emoji_run(b: Bridge, id: i64, alt: &str, scale: MessageScale) -> AnyElement {
    let alt = alt.to_owned();
    let file = computed(move || b.read(D::TIMELINE, |s| s.store.emoji_thumbnail(id)));
    let ready = computed(move || file.get().filter(|file| b.avatar_ready(*file)));
    dynamic(move || {
        if let Some(src) = ready.get().and_then(|file| b.avatar(file)) {
            return image(src)
                .w(move || scale.size() * 1.35)
                .h(move || scale.size() * 1.35)
                .object_fit(nsh_core::ResizeMode::Contain)
                .copy_text(alt.clone())
                .label(alt.clone())
                .test_id(&format!("custom-emoji-{id}"))
                .into_element();
        }
        let glyph = if alt == "\u{fffc}" {
            b.read(D::TIMELINE, |s| {
                s.store.custom_emoji(id).unwrap_or("✦").to_owned()
            })
        } else {
            alt.clone()
        };
        text(glyph).into_element()
    })
    .into_element()
}
