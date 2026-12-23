//! Grapheme-aware editing, byte cursors, display widths, and web URL validation.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub fn grapheme_width(grapheme: &str) -> usize {
    if grapheme == "\t" {
        return 4;
    }
    if grapheme.chars().any(char::is_control) {
        return 0;
    }
    if grapheme.len() == 1 {
        return 1;
    }
    // Match terminal cell widths: halfwidth kana sound marks occupy a
    // cell each, even though Unicode treats them as grapheme extensions.
    let marks = grapheme.matches(['\u{ff9e}', '\u{ff9f}']).count() as u16;
    let width = usize::from((grapheme.width() as u16).saturating_add(marks));
    if width == 1
        && grapheme.contains('\u{fe0f}')
        && grapheme.starts_with(|ch: char| !ch.is_ascii())
    {
        2
    } else {
        width
    }
}

pub fn width(text: &str) -> usize {
    text.graphemes(true).map(grapheme_width).sum()
}

pub const MAX_WEB_URL_BYTES: usize = 4096;

fn web_host(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || url.len() > MAX_WEB_URL_BYTES
        || url.contains(|ch: char| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = if let Some(ip) = authority.strip_prefix('[') {
        let (ip, suffix) = ip.split_once(']')?;
        ip.parse::<std::net::Ipv6Addr>().ok()?;
        (
            ip,
            if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':')?)
            },
        )
    } else {
        authority
            .split_once(':')
            .map_or((authority, None), |(host, port)| (host, Some(port)))
    };
    if host.is_empty()
        || host.contains(['@', '[', ']'])
        || port.is_some_and(|port| {
            port.is_empty()
                || !port.bytes().all(|byte| byte.is_ascii_digit())
                || port.parse::<u16>().is_err()
        })
    {
        return None;
    }
    Some(host)
}

pub fn web_url(url: &str) -> bool {
    web_host(url).is_some()
}

pub fn is_telegraph(url: &str) -> bool {
    web_host(url).is_some_and(|host| {
        let host = host.strip_suffix('.').unwrap_or(host);
        host.eq_ignore_ascii_case("telegra.ph") || host.eq_ignore_ascii_case("graph.org")
    })
}

pub fn ellipsize(text: &str, width: usize) -> String {
    if self::width(text) <= width {
        return text.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut output = String::new();
    let mut used = 0;
    for g in text.graphemes(true) {
        let size = grapheme_width(g);
        if used + size >= width {
            break;
        }
        output.push_str(g);
        used += size;
    }
    output.push('…');
    output
}

/// Editing intent independent of the host's key event representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    ProxyShortcut,
    KeyboardShortcut,
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    Enter,
    Tab,
    BackTab,
    Esc,
    Up,
    Down,
    PageUp,
    PageDown,
    Alternate,
    Other,
}

pub fn cursor(text: &str, position: usize) -> usize {
    if position >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .map(|(i, _)| i)
        .take_while(|i| *i <= position)
        .last()
        .unwrap_or(0)
}

pub fn insert(text: &mut String, position: &mut usize, value: &str, limit: usize) {
    *position = cursor(text, *position);
    let mut end = 0;
    for (i, g) in value.grapheme_indices(true) {
        if text.len() + i + g.len() > limit {
            break;
        }
        end = i + g.len();
    }
    text.insert_str(*position, &value[..end]);
    *position += end;
}

pub fn edit(text: &mut String, position: &mut usize, key: EditKey) -> bool {
    *position = cursor(text, *position);
    let before = *position;
    let prev = text[..*position]
        .grapheme_indices(true)
        .next_back()
        .map(|(i, _)| i)
        .unwrap_or(0);
    let next = text[*position..]
        .graphemes(true)
        .next()
        .map(|g| *position + g.len())
        .unwrap_or(*position);
    match key {
        EditKey::Left => *position = prev,
        EditKey::Right => *position = next,
        EditKey::Home => *position = text[..*position].rfind('\n').map(|i| i + 1).unwrap_or(0),
        EditKey::End => {
            *position = text[*position..]
                .find('\n')
                .map(|i| cursor(text, *position + i))
                .unwrap_or(text.len())
        }
        EditKey::Backspace if prev < *position => {
            text.replace_range(prev..*position, "");
            *position = prev;
            return true;
        }
        EditKey::Delete if next > *position => {
            text.replace_range(*position..next, "");
            return true;
        }
        EditKey::Char(c) => {
            insert(text, position, &c.to_string(), 262144);
            return true;
        }
        _ => {}
    }
    before != *position
}

pub fn prev_word(text: &str, position: usize) -> usize {
    let pos = cursor(text, position);
    if pos == 0 {
        return 0;
    }
    let slice = &text[..pos];
    let mut graphemes: Vec<(usize, &str)> = slice.grapheme_indices(true).collect();
    while let Some(&(_, g)) = graphemes.last() {
        if g.chars().all(char::is_whitespace) {
            graphemes.pop();
        } else {
            break;
        }
    }
    let Some(&(_, last)) = graphemes.last() else {
        return 0;
    };
    let is_word = |g: &str| g.chars().any(|c| c.is_alphanumeric() || c == '_');
    let target_word = is_word(last);
    let mut start = graphemes.last().unwrap().0;
    while let Some(&(i, g)) = graphemes.last() {
        if is_word(g) == target_word && !g.chars().all(char::is_whitespace) {
            start = i;
            graphemes.pop();
        } else {
            break;
        }
    }
    start
}

pub fn next_word(text: &str, position: usize) -> usize {
    let pos = cursor(text, position);
    if pos >= text.len() {
        return text.len();
    }
    let mut iter = text[pos..].grapheme_indices(true).peekable();
    while let Some(&(_, g)) = iter.peek() {
        if g.chars().all(char::is_whitespace) {
            iter.next();
        } else {
            break;
        }
    }
    let Some(&(_, first)) = iter.peek() else {
        return text.len();
    };
    let is_word = |g: &str| g.chars().any(|c| c.is_alphanumeric() || c == '_');
    let target_word = is_word(first);
    let mut end = pos;
    for (i, g) in iter {
        if is_word(g) == target_word && !g.chars().all(char::is_whitespace) {
            end = pos + i + g.len();
        } else {
            break;
        }
    }
    end
}

pub fn delete_prev_word(text: &mut String, position: &mut usize) -> bool {
    *position = cursor(text, *position);
    let target = prev_word(text, *position);
    if target < *position {
        text.replace_range(target..*position, "");
        *position = target;
        true
    } else {
        false
    }
}

pub fn move_vertical(text: &str, position: usize, width: usize, delta: isize) -> usize {
    let pos = cursor(text, position);
    let list = rows(text, width);
    if list.len() <= 1 || delta == 0 {
        return pos;
    }
    let current = list.iter().rposition(|row| row.start <= pos).unwrap_or(0);
    let target = current.saturating_add_signed(delta).min(list.len() - 1);
    if target == current {
        return pos;
    }
    let col = self::width(&text[list[current].start..pos.min(list[current].end)]);
    let row = list[target];
    let mut used = 0;
    for (i, g) in text[row.start..row.end].grapheme_indices(true) {
        let size = grapheme_width(g);
        if used + size > col {
            return row.start + i;
        }
        used += size;
    }
    row_cursor_end(text, &list, target)
}

pub fn row_cursor_end(text: &str, rows: &[Row], index: usize) -> usize {
    let row = rows[index];
    if rows
        .get(index + 1)
        .is_some_and(|next| next.start == row.end)
    {
        return text[row.start..row.end]
            .grapheme_indices(true)
            .next_back()
            .map_or(row.start, |(i, _)| row.start + i);
    }
    row.end
}

#[derive(Clone, Copy)]
pub struct Row {
    pub start: usize,
    pub end: usize,
}

pub fn rows(text: &str, width: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    scan_rows(text, width, |row| rows.push(row));
    rows
}

pub fn row_count(text: &str, width: usize) -> usize {
    let mut count = 0;
    scan_rows(text, width, |_| count += 1);
    count
}

pub fn scan_rows(text: &str, width: usize, mut emit: impl FnMut(Row)) {
    let width = width.max(1);
    let mut start = 0;
    let mut used = 0;
    for (i, g) in text.grapheme_indices(true) {
        if g == "\n" || g == "\r\n" {
            emit(Row { start, end: i });
            start = i + g.len();
            used = 0;
        } else {
            let size = grapheme_width(g);
            if used > 0 && used + size > width {
                emit(Row { start, end: i });
                start = i;
                used = 0;
            }
            used += size;
        }
    }
    emit(Row {
        start,
        end: text.len(),
    });
}
