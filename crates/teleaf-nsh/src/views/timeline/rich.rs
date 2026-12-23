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
        .is_some_and(|med| med.kind == MediaKind::Sticker)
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

pub(super) fn rich_text(
    b: Bridge,
    m: &Message,
    revealed: bool,
    highlight_query: &str,
) -> Option<Text> {
    let (body, base) = clean_body(m)?;
    let entities = &m.info.extras().entities;
    let hits = keyword_ranges(body, highlight_query);
    let scale = use_context::<MessageScale>().expect("chat appearance");
    let base_text = |s: String| text(s).text_size(move || scale.size()).text_color(INK);
    if entities.is_empty() && hits.is_empty() {
        return Some(base_text(body.to_owned()));
    }
    // Byte offsets normalized by core against `m.text`; shift by `base` for captions.
    let mut cuts = vec![0, body.len()];
    for e in entities {
        let s = e.start.saturating_sub(base).min(body.len());
        let end = e.end.saturating_sub(base).min(body.len());
        if s < end && body.is_char_boundary(s) && body.is_char_boundary(end) {
            cuts.extend([s, end]);
        }
    }
    for &(hs, he) in &hits {
        cuts.extend([hs, he]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let id = m.id;
    Some(
        base_text(String::new()).children(cuts.windows(2).filter_map(|p| {
            let part = body.get(p[0]..p[1])?;
            let mut span = text(part.to_owned());
            let mut link = None;
            let mut tag = None;
            let mut command = None;
            let mut spoiler = false;
            let is_hit = hits.iter().any(|&(hs, he)| hs <= p[0] && he >= p[1]);
            for e in entities.iter() {
                let s = e.start.saturating_sub(base).min(body.len());
                let end = e.end.saturating_sub(base).min(body.len());
                if s <= p[0] && end >= p[1] {
                    match &e.kind {
                        Kind::Bold => span = span.font_weight(FontWeight::BOLD),
                        Kind::Italic => span = span.italic(),
                        Kind::Code | Kind::Pre(_) => {
                            span = span.font_family("monospace").bg(CODE_BG)
                        }
                        Kind::BlockQuote => span = span.italic().text_color(ACCENT),
                        Kind::Underline => span = span.underline(),
                        Kind::Strike => span = span.line_through(),
                        Kind::Spoiler => spoiler = true,
                        Kind::Url => link = m.text.get(e.start..e.end).map(str::to_owned),
                        Kind::TextUrl(url) => link = Some(url.clone()),
                        Kind::Mention => link = Some(String::new()),
                        Kind::Hashtag | Kind::Cashtag => {
                            tag = m.text.get(e.start..e.end).map(str::to_owned)
                        }
                        Kind::BotCommand => command = m.text.get(e.start..e.end).map(str::to_owned),
                        _ => {}
                    }
                }
            }
            if spoiler {
                if !revealed {
                    span = text("••••");
                }
                span = span
                    .bg(FIELD)
                    .on_press(move || select(b, id, Action::ToggleSpoiler));
            } else {
                if is_hit {
                    span = span
                        .bg(SEARCH_HIT_BG)
                        .text_color(SEARCH_HIT_INK)
                        .font_weight(FontWeight::SEMIBOLD);
                }
                if let Some(url) = link {
                    if !is_hit {
                        span = span.text_color(ACCENT);
                    }
                    span = span.underline().on_press(move || {
                        if url.is_empty() {
                            select(b, id, Action::OpenMessageLink)
                        } else {
                            b.dispatch(Cmd::OpenUrl(url.clone()))
                        }
                    });
                } else if let Some(query) = tag {
                    if !is_hit {
                        span = span.text_color(ACCENT);
                    }
                    span = span.on_press(move || {
                        b.dispatch(Cmd::SearchChat {
                            query: query.clone(),
                            filter: MediaFilter::All,
                        })
                    });
                } else if let Some(cmd) = command {
                    if !is_hit {
                        span = span.text_color(ACCENT);
                    }
                    span = span.on_press(move || b.dispatch(Cmd::SetDraft(format!("{cmd} "))));
                }
            }
            Some(span)
        })),
    )
}
