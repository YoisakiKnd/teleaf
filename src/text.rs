//! Byte cursors on grapheme boundaries; terminal columns are display widths.
use crossterm::event::KeyCode;
#[cfg(test)]
use unicode_segmentation::UnicodeSegmentation;

pub use teleaf_core::text::*;

pub fn edit_key(code: KeyCode) -> EditKey {
    match code {
        KeyCode::Char(c) => EditKey::Char(c),
        KeyCode::Backspace => EditKey::Backspace,
        KeyCode::Delete => EditKey::Delete,
        KeyCode::Left => EditKey::Left,
        KeyCode::Right => EditKey::Right,
        KeyCode::Home => EditKey::Home,
        KeyCode::End => EditKey::End,
        KeyCode::Enter => EditKey::Enter,
        KeyCode::Tab => EditKey::Tab,
        KeyCode::BackTab => EditKey::BackTab,
        KeyCode::Esc => EditKey::Esc,
        KeyCode::Up => EditKey::Up,
        KeyCode::Down => EditKey::Down,
        KeyCode::PageUp => EditKey::PageUp,
        KeyCode::PageDown => EditKey::PageDown,
        KeyCode::F(8) => EditKey::KeyboardShortcut,
        KeyCode::F(9) => EditKey::ProxyShortcut,
        KeyCode::F(5) => EditKey::Alternate,
        _ => EditKey::Other,
    }
}

pub fn edit(text: &mut String, position: &mut usize, key: KeyCode) -> bool {
    teleaf_core::text::edit(text, position, edit_key(key))
}

#[cfg(test)]
pub fn hit(text: &str, row: Row, column: usize, masked: bool) -> usize {
    let mut used = 0;
    for (i, g) in text[row.start..row.end].grapheme_indices(true) {
        let size = if masked { 1 } else { grapheme_width(g) };
        if column < used + size {
            return row.start + i;
        }
        used += size;
    }
    row.end
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wraps_tabs_words_and_crlf_keep_cursor_boundaries() {
        assert_eq!(move_vertical("abcd", 4, 2, -1), 1);
        assert_eq!(width("\t中"), 6);
        let mut value = "看，中文😀".to_string();
        let mut pos = value.len();
        delete_prev_word(&mut value, &mut pos);
        delete_prev_word(&mut value, &mut pos);
        assert_eq!(value, "看，");
        assert_eq!(next_word(&value, 0), 3);
        pos = 0;
        edit(&mut "a\r\nb".into(), &mut pos, KeyCode::End);
        assert_eq!(pos, 1);
    }
    #[test]
    fn halfwidth_sound_marks_match_terminal_cells() {
        use ratatui::buffer::CellWidth;
        for text in ["ｶﾞ", "ﾊﾟ", "ﾞ", "ガ", "ｶ゙"] {
            assert_eq!(width(text), usize::from(text.cell_width()), "{text}");
        }
    }

    #[test]
    fn emoji_presentation_uses_the_same_columns_in_wrap_hit_and_ellipsis() {
        let pencil = "✏️";
        let value = "✏️中a";
        assert_eq!(width(pencil), 2);
        assert_eq!(width(value), 5);
        let rows = rows(value, 3);
        assert_eq!(&value[rows[0].start..rows[0].end], pencil);
        assert_eq!(&value[rows[1].start..rows[1].end], "中a");
        assert_eq!(
            hit(
                value,
                Row {
                    start: 0,
                    end: value.len()
                },
                1,
                false
            ),
            0
        );
        assert_eq!(
            hit(
                value,
                Row {
                    start: 0,
                    end: value.len()
                },
                2,
                false
            ),
            pencil.len()
        );
        assert_eq!(ellipsize(value, 3), "✏️…");
        assert_eq!(width("a\u{fe0f}"), 1);
    }

    #[test]
    fn telegraph_capability_matches_the_url_host() {
        for url in [
            "HTTPS://Telegra.Ph/article",
            "http://graph.org:443/article",
            "https://graph.org./article",
        ] {
            assert!(is_telegraph(url));
        }
        for url in [
            "https://telegra.ph.example.com/test",
            "https://telegra.ph@other.test/test",
            "https://other.test/?page=https://graph.org",
            "https://graph.org:bad/test",
            "file://graph.org/test",
        ] {
            assert!(!is_telegraph(url), "{url}");
        }
    }

    #[test]
    fn unicode_cursor_insert_delete_and_click_use_graphemes() {
        let mut text = "中👨‍👩‍👧‍👦e\u{301}文".to_owned();
        let mut pos = usize::MAX;
        edit(&mut text, &mut pos, KeyCode::Left);
        edit(&mut text, &mut pos, KeyCode::Backspace);
        assert_eq!(text, "中👨‍👩‍👧‍👦文");
        insert(&mut text, &mut pos, "好", 100);
        assert_eq!(text, "中👨‍👩‍👧‍👦好文");
        let row = rows(&text, 20)[0];
        assert_eq!(hit(&text, row, 2, false), "中".len());
        assert_eq!(hit(&text, row, 3, false), "中".len());
        assert_eq!(row_count("ab\n中文\n", 2), 4);
    }

    #[test]
    fn vertical_movement_and_word_editing_respect_graphemes_and_widths() {
        let mut text = "hello world\n中文测试行".to_owned();
        let mut pos = text.len();
        let up = move_vertical(&text, pos, 20, -1);
        assert!(up <= "hello world".len());
        let down = move_vertical(&text, up, 20, 1);
        assert!(down > "hello world".len());
        assert!(delete_prev_word(&mut text, &mut pos));
        assert_eq!(text, "hello world\n");
        let word_end = next_word("hello world", 0);
        assert_eq!(word_end, 5);
        assert_eq!(prev_word("hello world", 11), 6);
    }
}
