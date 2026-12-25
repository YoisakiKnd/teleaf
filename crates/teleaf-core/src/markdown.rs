//! A bounded Markdown subset for outgoing TDLib formattedText.
use serde_json::{Value, json};

const MAX_ENTITIES: usize = 100;
const MAX_DEPTH: usize = 8;

pub fn formatted_text(input: &str) -> Value {
    let mut parser = Parser {
        text: String::with_capacity(input.len()),
        units: 0,
        entities: Vec::new(),
        work: input.len().saturating_mul(12),
    };
    parser.parse(input, 0, false);
    parser.entities.sort_by_key(|entity| {
        (
            entity["offset"].as_i64(),
            std::cmp::Reverse(entity["length"].as_i64()),
        )
    });
    json!({"@type":"formattedText","text":parser.text,"entities":parser.entities})
}

/// Use the send parser for the preview, including TDLib's UTF-16 offsets.
pub fn preview(input: &str) -> crate::store::Message {
    projected(formatted_text(input.trim()))
}

// Cloud drafts carry formatted text, not Markdown. Reconstruct the editable
// source from the same UTF-16 projection as incoming messages, not just text.
pub(crate) fn draft_source(formatted: &Value) -> Option<String> {
    let text = formatted["text"].as_str().unwrap_or_default();
    if text.chars().count() > 65536
        || formatted["entities"]
            .as_array()
            .is_some_and(|e| e.len() > 256)
    {
        return None;
    }
    if formatted["entities"].as_array().is_none_or(Vec::is_empty)
        && formatted_text(text)["text"] == text
    {
        return Some(text.to_owned());
    }
    let source = projected(formatted.clone()).edit_markdown();
    // Never downgrade overlapping styles, hidden text or links to plaintext.
    // Compare UTF-16 ranges and their payloads, not the order of nested spans.
    let check = formatted_text(&source);
    (source.chars().count() <= 65536
        && check["text"] == text
        && draft_styles(formatted) == draft_styles(&check))
    .then_some(source)
}

fn draft_styles(v: &Value) -> Vec<(i64, i64, &str, &str, i64)> {
    use crate::store::integer;
    let mut spans = Vec::new();
    for e in v["entities"].as_array().into_iter().flatten() {
        let ty = &e["type"];
        let kind = ty["@type"].as_str().unwrap_or_default();
        // TDLib detects these again when sending; they have no Markdown marker.
        if matches!(
            kind,
            "textEntityTypeUrl"
                | "textEntityTypeMention"
                | "textEntityTypeBotCommand"
                | "textEntityTypeHashtag"
                | "textEntityTypeCashtag"
                | "textEntityTypeEmailAddress"
                | "textEntityTypePhoneNumber"
                | "textEntityTypeMediaTimestamp"
        ) {
            continue;
        }
        let argument = ty
            .get("url")
            .or_else(|| ty.get("language"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let id = integer(ty.get("user_id").or_else(|| ty.get("custom_emoji_id")));
        spans.push((
            integer(e.get("offset")),
            integer(e.get("length")),
            kind,
            argument,
            id,
        ));
    }
    spans.sort_unstable();
    spans
}

fn projected(formatted: Value) -> crate::store::Message {
    let text = formatted["text"].as_str().unwrap_or_default().to_owned();
    let content = json!({"@type":"messageText","text":formatted});
    let entities = crate::store::parse_entities(Some(&content), &text);
    let mut message = crate::store::Message {
        text,
        ..Default::default()
    };
    message.info.extras_mut().entities = entities;
    message
}

fn url_length(text: &str) -> Option<usize> {
    if text
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
        || text
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        // Pipes aren't valid unescaped URL characters. Don't swallow an
        // immediately adjacent spoiler while preserving underscores in paths.
        Some(
            text.find(|c: char| c.is_whitespace() || c == '|')
                .unwrap_or(text.len()),
        )
    } else {
        None
    }
}

/// Open outer spans first. Store ranges are UTF-8 byte offsets.
pub fn to_markdown(text: &str, entities: &[crate::store::TextEntity]) -> String {
    use crate::store::EntityKind as Kind;
    let mut spans: Vec<_> = entities
        .iter()
        .take(MAX_ENTITIES)
        .filter(|e| e.start < e.end && text.get(e.start..e.end).is_some())
        .collect();
    spans.sort_by_key(|e| {
        (
            e.start,
            !matches!(e.kind, Kind::BlockQuote | Kind::ExpandableBlockQuote),
            std::cmp::Reverse(e.end),
        )
    });
    let mut quote = None;
    let mut out = String::with_capacity(text.len());
    let mut stack = Vec::<(usize, String, bool)>::new();
    let mut cursor = 0;
    let mut url_end = 0;
    for (i, ch) in text.char_indices() {
        while stack.last().is_some_and(|s| s.0 == i) {
            out.push_str(&stack.pop().unwrap().1);
        }
        if let Some((end, prefix)) = quote {
            if end <= i {
                quote = None;
            } else if text[..i].ends_with('\n') {
                out.push_str(prefix);
            }
        }
        while let Some(e) = spans.get(cursor).filter(|e| e.start == i) {
            cursor += 1;
            if stack.last().is_some_and(|s| s.2 || e.end > s.0) {
                continue;
            }
            let marker = match &e.kind {
                Kind::Bold => "**",
                Kind::Italic
                    if spans.iter().any(|other| {
                        matches!(other.kind, Kind::Bold)
                            && (other.start == e.start || other.end == e.end)
                            && (other.start, other.end) != (e.start, e.end)
                    }) =>
                {
                    "_"
                }
                Kind::Italic => "*",
                Kind::Underline => "__",
                Kind::BlockQuote | Kind::ExpandableBlockQuote => {
                    let prefix = if matches!(e.kind, Kind::ExpandableBlockQuote) {
                        ">> "
                    } else {
                        "> "
                    };
                    out.push_str(prefix);
                    quote = Some((e.end, prefix));
                    continue;
                }
                Kind::MentionName(id) | Kind::CustomEmoji(id) => {
                    let target = if matches!(e.kind, Kind::MentionName(_)) {
                        "user"
                    } else {
                        "emoji"
                    };
                    out.push('[');
                    stack.push((e.end, format!("](tg://{target}?id={id})"), false));
                    continue;
                }
                Kind::Strike => "~~",
                Kind::Spoiler => "||",
                Kind::Code => "`",
                Kind::TextUrl(url) if crate::text::web_url(url) => {
                    out.push('[');
                    stack.push((e.end, format!("]({url})"), false));
                    continue;
                }
                Kind::Pre(lang) => {
                    out.push_str("```");
                    out.push_str(lang);
                    out.push('\n');
                    stack.push((e.end, "\n```".into(), true));
                    continue;
                }
                _ => continue,
            };
            out.push_str(marker);
            stack.push((e.end, marker.into(), marker == "`"));
        }
        if i >= url_end
            && let Some(len) = url_length(&text[i..])
        {
            url_end = i + len;
        }
        if quote.is_none()
            && ch == '>'
            && (i == 0 || text[..i].ends_with('\n'))
            && !stack.last().is_some_and(|s| s.2)
            && (text[i..].starts_with("> ") || text[i..].starts_with(">> "))
        {
            out.push('\\');
        }
        if i >= url_end && !stack.last().is_some_and(|s| s.2) && "*_`~|[]".contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    for (_, close, _) in stack.into_iter().rev() {
        out.push_str(&close);
    }
    out
}

struct Parser {
    text: String,
    units: usize,
    entities: Vec<Value>,
    work: usize,
}

struct Markup<'a> {
    body: &'a str,
    rest: &'a str,
    kind: &'static str,
    argument: &'a str,
    literal: bool,
}

impl Parser {
    fn push(&mut self, value: &str) {
        self.text.push_str(value);
        self.units += value.encode_utf16().count();
    }

    fn parse(&mut self, mut rest: &str, depth: usize, in_link: bool) {
        let mut previous = None;
        while !rest.is_empty() {
            if self.work == 0 || depth >= MAX_DEPTH || self.entities.len() == MAX_ENTITIES {
                self.push(rest);
                return;
            }
            // Only interpret explicit quote prefixes at the start of a line.
            if depth == 0 && previous.is_none_or(|ch| ch == '\n') {
                if rest.starts_with("\\> ") || rest.starts_with("\\>> ") {
                    self.push(">");
                    rest = &rest[2..];
                    previous = Some('>');
                    continue;
                }
                if let Some(consumed) = self.quote(rest) {
                    rest = &rest[consumed..];
                    previous = Some('>');
                    continue;
                }
            }
            if let Some(end) = url_length(rest) {
                self.push(&rest[..end]);
                previous = rest[..end].chars().next_back();
                rest = &rest[end..];
                continue;
            }
            let ch = rest.chars().next().unwrap();
            if ch == '\\'
                && let Some(next) = rest[1..].chars().next()
                && "\\*_`~|[]".contains(next)
            {
                if next == '\\' || (previous == Some(':') && next == '_') {
                    self.push(&rest[..2]);
                } else {
                    self.push(&rest[1..2]);
                }
                rest = &rest[2..];
                previous = Some(next);
                continue;
            }
            let markup = match ch {
                '`' if rest.starts_with("```") => {
                    if depth == 0 && previous.is_none_or(|c| c == '\n') {
                        let Some(fence) = self.fence(rest) else {
                            self.push(&rest[..3]);
                            rest = &rest[3..];
                            previous = Some('`');
                            continue;
                        };
                        Some(fence)
                    } else {
                        None
                    }
                }
                '[' if !in_link => self.link(rest),
                '*' if rest.starts_with("***") && self.entities.len() + 2 <= MAX_ENTITIES => {
                    self.inline(rest, "***")
                }
                '*' => self.inline(rest, if rest.starts_with("**") { "**" } else { "*" }),
                // Don't reinterpret identifiers or common Python special names
                // pasted into a chat as underline markup.
                '_' if rest.starts_with("__") => {
                    if previous.is_some_and(|c: char| c.is_ascii_alphanumeric()) {
                        None
                    } else {
                        self.inline(rest, "__").filter(|m| {
                            !matches!(
                                m.body,
                                "init"
                                    | "main"
                                    | "name"
                                    | "file"
                                    | "class"
                                    | "self"
                                    | "repr"
                                    | "str"
                                    | "dict"
                                    | "new"
                                    | "all"
                            )
                        })
                    }
                }
                '_' if !previous.is_some_and(char::is_alphanumeric) => self.inline(rest, "_"),
                '`' if !in_link => self.inline(rest, "`"),
                '~' if rest.starts_with("~~") => self.inline(rest, "~~"),
                '|' if rest.starts_with("||") => self.inline(rest, "||"),
                _ => None,
            };
            if let Some(markup) = markup {
                let start = self.units;
                // Reserve the outer entity before parsing nested styles.
                let index = self.entities.len();
                self.entities.push(Value::Null);
                let combined = rest.starts_with("***");
                if combined {
                    self.entities.push(Value::Null);
                }
                if markup.literal {
                    self.push(markup.body);
                } else {
                    self.parse(
                        markup.body,
                        depth + 1,
                        in_link
                            || matches!(
                                markup.kind,
                                "textEntityTypeTextUrl"
                                    | "textEntityTypeMentionName"
                                    | "textEntityTypeCustomEmoji"
                            ),
                    );
                }
                let mut kind = json!({"@type":markup.kind});
                match markup.kind {
                    "textEntityTypePreCode" => kind["language"] = json!(markup.argument),
                    "textEntityTypeMentionName" => {
                        kind["user_id"] = json!(markup.argument.parse::<i64>().unwrap())
                    }
                    "textEntityTypeCustomEmoji" => kind["custom_emoji_id"] = json!(markup.argument),
                    "textEntityTypeTextUrl" => kind["url"] = json!(markup.argument),
                    _ => {}
                }
                self.entities[index] = json!({
                    "@type":"textEntity","offset":start,"length":self.units - start,"type":kind
                });
                if combined {
                    self.entities[index + 1] = self.entities[index].clone();
                    self.entities[index + 1]["type"]["@type"] = json!("textEntityTypeItalic");
                }
                previous = rest[..rest.len() - markup.rest.len()].chars().next_back();
                rest = markup.rest;
            } else {
                // Consume marker runs together so an unmatched ** does not turn into *.
                let size = if "*_`~|".contains(ch) {
                    rest.bytes().take_while(|&b| b == ch as u8).count()
                } else {
                    ch.len_utf8()
                };
                self.push(&rest[..size]);
                rest = &rest[size..];
                previous = Some(ch);
            }
        }
    }

    fn quote(&mut self, input: &str) -> Option<usize> {
        let (prefix, kind) = if input.starts_with(">> ") {
            (">> ", "textEntityTypeExpandableBlockQuote")
        } else if input.starts_with("> ") {
            ("> ", "textEntityTypeBlockQuote")
        } else {
            return None;
        };
        let mut body = String::new();
        let mut end = 0;
        for line in input.split_inclusive('\n') {
            let Some(content) = line.strip_prefix(prefix) else {
                break;
            };
            // A run of empty quotes may be scanned again from the next line.
            self.work = self.work.saturating_sub(line.len());
            if self.work == 0 {
                return None;
            }
            body.push_str(content);
            end += line.len();
        }
        if body.ends_with('\n') {
            body.pop();
            end -= 1;
            if body.ends_with('\r') {
                body.pop();
                end -= 1;
            }
        }
        if body.trim().is_empty() {
            return None;
        }
        let start = self.units;
        let index = self.entities.len();
        self.entities.push(Value::Null);
        self.parse(&body, 1, false);
        self.entities[index] = json!({"@type":"textEntity","offset":start,"length":self.units-start,"type":{"@type":kind}});
        Some(end)
    }

    // Charge each scan against the same work budget, including recursive parses.
    fn until(&mut self, text: &str, marker: char, multiline: bool) -> Option<usize> {
        let mut escaped = false;
        for (i, ch) in text.char_indices() {
            self.work = self.work.checked_sub(1)?;
            if !multiline && (ch == '\n' || ch == '\r') {
                break;
            }
            if ch == marker && !escaped {
                return Some(i);
            }
            escaped = marker != '`' && ch == '\\' && !escaped;
        }
        None
    }

    fn inline<'a>(&mut self, input: &'a str, marker: &str) -> Option<Markup<'a>> {
        let body = &input[marker.len()..];
        let first = body.chars().next()?;
        if first == marker.chars().next()? || (marker != "`" && first.is_whitespace()) {
            return None;
        }
        let ch = marker.chars().next()?;
        let mut offset = 0;
        // A toolbar selection (and a received entity being edited) may span
        // several lines. Only inline code is restricted to a single line.
        while let Some(found) = self.until(&body[offset..], ch, marker != "`") {
            let end = offset + found;
            let run = body[end..].bytes().take_while(|&b| b == ch as u8).count();
            self.work = self.work.saturating_sub(run.saturating_sub(1));
            if self.work == 0 {
                return None;
            }
            offset = end + run;
            // A closing delimiter and the next opening delimiter can touch,
            // e.g. **bold***italic* or ||one||||two||.
            let adjacent = ((ch == '*' && run == 3 && marker.len() < 3)
                || (matches!(ch, '|' | '~' | '_' | '*') && run == 4 && marker.len() == 2))
                && body[offset..]
                    .chars()
                    .next()
                    .is_some_and(|c| !c.is_whitespace());
            if (run == marker.len() || adjacent)
                && end > 0
                && (marker == "`" || !body[..end].ends_with(char::is_whitespace))
                && (marker != "_" || !body[offset..].starts_with(char::is_alphanumeric))
            {
                let kind = match marker {
                    "**" | "***" => "textEntityTypeBold",
                    "*" | "_" => "textEntityTypeItalic",
                    "__" => "textEntityTypeUnderline",
                    "`" => "textEntityTypeCode",
                    "~~" => "textEntityTypeStrikethrough",
                    "||" => "textEntityTypeSpoiler",
                    _ => unreachable!(),
                };
                return Some(Markup {
                    body: &body[..end],
                    rest: &body[end + marker.len()..],
                    kind,
                    argument: "",
                    literal: marker == "`",
                });
            }
        }
        None
    }

    fn link<'a>(&mut self, input: &'a str) -> Option<Markup<'a>> {
        let input = &input[1..];
        let end = self.until(input, ']', false)?;
        let url_and_rest = input[end + 1..].strip_prefix('(')?;
        let mut parentheses = 0usize;
        let mut url_end = None;
        for (i, ch) in url_and_rest.char_indices() {
            self.work = self.work.checked_sub(1)?;
            match ch {
                '(' => parentheses += 1,
                ')' if parentheses == 0 => {
                    url_end = Some(i);
                    break;
                }
                ')' => parentheses -= 1,
                _ if ch.is_whitespace() || ch.is_control() || ch == '\\' => return None,
                _ => {}
            }
        }
        let url_end = url_end?;
        let url = &url_and_rest[..url_end];
        let body = &input[..end];
        let (kind, argument) = if crate::text::web_url(url) {
            ("textEntityTypeTextUrl", url)
        } else if let Some(id) = url
            .strip_prefix("tg://user?id=")
            .filter(|id| id.parse::<i64>().is_ok_and(|n| n > 0))
        {
            ("textEntityTypeMentionName", id)
        } else {
            let id = url
                .strip_prefix("tg://emoji?id=")
                .filter(|id| id.parse::<i64>().is_ok_and(|n| n != 0))?;
            ("textEntityTypeCustomEmoji", id)
        };
        (end > 0 && !body.contains('[')).then_some(Markup {
            body,
            rest: &url_and_rest[url_end + 1..],
            kind,
            argument,
            literal: false,
        })
    }

    fn fence<'a>(&mut self, input: &'a str) -> Option<Markup<'a>> {
        let input = &input[3..];
        let header_end = self.until(input, '\n', true)?;
        let language = input[..header_end].trim();
        if language.len() > 32
            || !language
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-+#.".contains(&b))
        {
            return None;
        }
        let body = &input[header_end + 1..];
        let mut offset = 0;
        for line in body.split_inclusive('\n') {
            self.work = self.work.saturating_sub(line.len());
            if self.work == 0 {
                return None;
            }
            if line.trim_end_matches(['\r', '\n', ' ', '\t']) == "```" {
                let code = body[..offset].strip_suffix('\n')?;
                let code = code.strip_suffix('\r').unwrap_or(code);
                let rest = &body[offset + line.trim_end_matches(['\r', '\n']).len()..];
                return (!code.is_empty()).then_some(Markup {
                    body: code,
                    rest,
                    kind: if language.is_empty() {
                        "textEntityTypePre"
                    } else {
                        "textEntityTypePreCode"
                    },
                    argument: language,
                    literal: true,
                });
            }
            offset += line.len();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn url_code_escape_and_bad_fence_do_not_swallow_styles() {
        let result = formatted_text("https://e.com/_a_/*x* `C:\\` \\*x\\*\n```rust\n***ok***");
        assert_eq!(
            result["text"],
            "https://e.com/_a_/*x* C:\\ *x*\n```rust\nok"
        );
        assert_eq!(result["entities"].as_array().unwrap().len(), 3);
    }
    #[test]
    fn editing_formatted_text_round_trips() {
        let source = "https://e.com/_raw_/ 😀 **outer _inner_** ***a*** ~~b~~ ||c|| [d](https://e.com) `x`\n```rs\nx()\n```";
        let formatted = formatted_text(source);
        let text = formatted["text"].as_str().unwrap();
        let content = json!({"@type":"messageText","text":formatted});
        let spans = crate::store::parse_entities(Some(&content), text);
        assert_eq!(formatted_text(&to_markdown(text, &spans)), formatted);
    }
    use super::*;

    #[test]
    fn outgoing_markdown_uses_utf16_offsets_after_removing_markers() {
        let input = "中😀 **粗体** *ital* _斜_ `✏️` ~~删~~ ||藏|| [链接😀](https://telegra.ph/demo)\n```rust\nlet 猫 = \"🐈\";\n```";
        let expected = "中😀 粗体 ital 斜 ✏️ 删 藏 链接😀\nlet 猫 = \"🐈\";";
        let result = formatted_text(input);
        assert_eq!(result["text"], expected);
        let entities = result["entities"].as_array().unwrap();
        let types = [
            ("粗体", "Bold"),
            ("ital", "Italic"),
            ("斜", "Italic"),
            ("✏️", "Code"),
            ("删", "Strikethrough"),
            ("藏", "Spoiler"),
            ("链接😀", "TextUrl"),
            ("let 猫 = \"🐈\";", "PreCode"),
        ];
        assert_eq!(entities.len(), types.len());
        assert_eq!(entities[0]["offset"], 4);
        for (entity, (body, kind)) in entities.iter().zip(types) {
            let byte = expected.find(body).unwrap();
            assert_eq!(entity["offset"], expected[..byte].encode_utf16().count());
            assert_eq!(entity["length"], body.encode_utf16().count());
            assert_eq!(entity["type"]["@type"], format!("textEntityType{kind}"));
        }
        assert_eq!(entities[6]["type"]["url"], "https://telegra.ph/demo");
        assert_eq!(entities[7]["type"]["language"], "rust");
    }

    #[test]
    fn ordinary_text_unclosed_markers_and_non_web_links_stay_literal() {
        for plain in [
            "**未闭合\n*bad _plain_text_here `bad\n~~bad ||bad",
            "C:\\_file and snake_case_123",
            "[link](file:///tmp/file) [link](https://example.com",
            "5 * 4 and a_b_c",
            "__init__ __name__ == '__main__' snake__case__",
            "prefix \\\\ literal",
        ] {
            let result = formatted_text(plain);
            assert_eq!(result["text"], plain, "{plain}");
            assert_eq!(result["entities"], json!([]));
        }
        let result = formatted_text("**粗体 _斜😀_**\n```\r\n  a\r\n```");
        assert_eq!(result["text"], "粗体 斜😀\n  a");
        assert_eq!(result["entities"][1]["offset"], 3);
        assert_eq!(result["entities"][1]["length"], 3);
        assert_eq!(result["entities"][2]["type"]["@type"], "textEntityTypePre");
    }

    #[test]
    fn link_destinations_can_include_balanced_parentheses_and_have_styled_labels() {
        let result = formatted_text("**参见 [ _条目_](https://example.com/wiki/A_(B))**");
        assert_eq!(result["text"], "参见  条目");
        assert_eq!(
            result["entities"][1]["type"]["url"],
            "https://example.com/wiki/A_(B)"
        );
        assert_eq!(
            result["entities"][2]["type"]["@type"],
            "textEntityTypeItalic"
        );
    }

    #[test]
    fn parsing_has_bounded_work_and_entity_count() {
        let result = formatted_text(&"**bold** ".repeat(MAX_ENTITIES + 2));
        assert_eq!(result["entities"].as_array().unwrap().len(), MAX_ENTITIES);
        assert!(
            result["text"]
                .as_str()
                .unwrap()
                .ends_with("**bold** **bold** ")
        );
        let input = "[".repeat(32 * 1024);
        assert_eq!(formatted_text(&input)["text"], input);
    }
}

#[cfg(test)]
mod rich_tests {
    use super::*;
    #[test]
    fn cloud_and_adjacent_styles_do_not_swallow_spoilers() {
        let value = formatted_text("**甲***乙* https://example.org/a_b||秘密||||后文||");
        assert_eq!(value["text"], "甲乙 https://example.org/a_b秘密后文");
        assert_eq!(value["entities"].as_array().unwrap().len(), 4);
        assert_eq!(formatted_text(&draft_source(&value).unwrap()), value);
        let raw = json!({"text":"__init__", "entities":[]});
        assert_eq!(
            formatted_text(&draft_source(&raw).unwrap())["text"],
            raw["text"]
        );
        let malformed = json!({"text":"😀test", "entities":[{"type":{"@type":"textEntityTypeSpoiler"},"offset":1,"length":1}]});
        assert!(draft_source(&malformed).is_none());
        let crossing = json!({"text":"abcdef", "entities":[
            {"type":{"@type":"textEntityTypeBold"},"offset":0,"length":4},
            {"type":{"@type":"textEntityTypeItalic"},"offset":2,"length":4}]});
        assert!(draft_source(&crossing).is_none());
    }

    #[test]
    fn multiline_styles_survive_edit_without_exposing_spoilers() {
        let draft = "前😀||第一行\n**第二行**||后";
        let message = preview(draft);
        assert_eq!(message.text, "前😀第一行\n第二行后");
        assert_eq!(message.snippet(0, 80), "前😀██后");
        assert_eq!(
            formatted_text(&message.edit_markdown()),
            formatted_text(draft)
        );
        let empty = "> \n".repeat(8192);
        assert_eq!(formatted_text(&empty)["text"], empty);
    }

    #[test]
    fn everyday_formats_survive_edit_and_preview() {
        let input = "🌿 __下划线__\n> **转述**\n> 第二行\n>> ||隐藏||\n>> [好友](tg://user?id=48) [🌙](tg://emoji?id=1234567890123456)\n正文";
        let value = formatted_text(input);
        assert_eq!(
            value["text"],
            "🌿 下划线\n转述\n第二行\n隐藏\n好友 🌙\n正文"
        );
        assert_eq!(value["entities"][0]["offset"], 3);
        assert_eq!(
            value["entities"][0]["type"]["@type"],
            "textEntityTypeUnderline"
        );
        assert_eq!(value["entities"][1]["length"], 6);
        assert_eq!(
            value["entities"][3]["type"]["@type"],
            "textEntityTypeExpandableBlockQuote"
        );
        assert_eq!(value["entities"][5]["type"]["user_id"], 48);
        assert_eq!(
            value["entities"][6]["type"]["custom_emoji_id"],
            "1234567890123456"
        );
        let preview = preview(input);
        assert_eq!(formatted_text(&draft_source(&value).unwrap()), value);
        assert_eq!(formatted_text(&preview.edit_markdown()), value);
        assert_eq!(formatted_text(r"\> 原样")["text"], "> 原样");
        assert_eq!(formatted_text("1 > 0\n>>x")["text"], "1 > 0\n>>x");
    }
}
