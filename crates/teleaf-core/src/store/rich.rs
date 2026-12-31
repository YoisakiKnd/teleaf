use super::*;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollOption {
    pub text: String,
    pub voter_count: i64,
    pub percentage: u8,
    pub chosen: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollInfo {
    pub poll_id: i64,
    pub question: String,
    pub options: Vec<PollOption>,
    pub total_voter_count: i64,
    pub is_closed: bool,
    pub is_anonymous: bool,
    pub allows_multiple_answers: bool,
    pub is_quiz: bool,
    pub correct_option_id: Option<usize>,
    pub explanation: String,
}
fn formatted(v: &Value, n: usize) -> String {
    bounded_text(Some(v.get("text").unwrap_or(v)), n)
}
impl PollInfo {
    pub(super) fn parse(p: &Value) -> Option<Box<Self>> {
        let t = &p["type"];
        let poll_id = integer(p.get("id"));
        if poll_id == 0 {
            return None;
        }
        let options = p["options"]
            .as_array()?
            .iter()
            .take(32)
            .map(|o| PollOption {
                text: formatted(&o["text"], 256),
                voter_count: integer(o.get("voter_count")).max(0),
                percentage: integer(o.get("vote_percentage").or(o.get("percentage"))).clamp(0, 100)
                    as u8,
                chosen: o["is_chosen"] == true,
            })
            .collect();
        Some(Box::new(Self {
            poll_id,
            question: formatted(&p["question"], 512),
            options,
            total_voter_count: integer(p.get("total_voter_count")).max(0),
            is_closed: p["is_closed"] == true,
            is_anonymous: p["is_anonymous"] == true,
            allows_multiple_answers: t["allow_multiple_answers"] == true
                || t["allows_multiple_answers"] == true,
            is_quiz: kind(t) == "pollTypeQuiz",
            correct_option_id: t["correct_option_id"]
                .as_u64()
                .or_else(|| t["correct_option_ids"][0].as_u64())
                .map(|i| i as usize),
            explanation: formatted(&t["explanation"], 1024),
        }))
    }
    pub(super) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.options.capacity() * std::mem::size_of::<PollOption>()
            + self
                .options
                .iter()
                .map(|o| o.text.capacity())
                .sum::<usize>()
            + self.question.capacity()
            + self.explanation.capacity()
    }
    pub fn voted(&self) -> bool {
        self.options.iter().any(|o| o.chosen)
    }
    pub fn label(&self) -> String {
        format!(
            "{} · {} · {} 人{}",
            if self.is_quiz {
                "测验"
            } else if self.allows_multiple_answers {
                "多选"
            } else {
                "单选"
            },
            if self.is_anonymous {
                "匿名"
            } else {
                "公开"
            },
            self.total_voter_count,
            if self.is_closed { " · 已结束" } else { "" }
        )
    }
    pub fn option_line(&self, i: usize, checked: bool, width: usize) -> String {
        let o = &self.options[i];
        let mark = if checked { "[●]" } else { "[○]" };
        let mut stats = String::new();
        if self.is_closed || self.voted() {
            let n = usize::from(o.percentage) / 10;
            stats = format!(
                " [{}{}] {}%/{}票{}",
                "#".repeat(n),
                "-".repeat(10 - n),
                o.percentage,
                o.voter_count,
                if self.correct_option_id == Some(i) {
                    " ✓"
                } else {
                    ""
                }
            );
        }
        let text = crate::text::ellipsize(
            &o.text,
            width.saturating_sub(4 + unicode_width::UnicodeWidthStr::width(stats.as_str())),
        );
        format!("{mark} {text}{stats}")
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecklistTask {
    pub id: i32,
    pub text: String,
    pub completed: bool,
}

#[derive(Clone, PartialEq)]
pub enum Detail {
    Location {
        lat: f64,
        lon: f64,
        title: String,
        address: String,
    },
    Contact {
        name: String,
        phone: String,
    },
    Dice {
        emoji: String,
        value: i64,
    },
    Call {
        reason: &'static str,
        duration: i64,
    },
    Checklist {
        title: String,
        tasks: Vec<ChecklistTask>,
    },
    Service {
        label: &'static str,
        subject: String,
        id: i64,
    },
}
impl Detail {
    pub(super) fn parse(c: &Value) -> Option<Box<Self>> {
        let num = |key: &str| integer(c.get(key));
        let field = |path: &str| bounded_text(c.pointer(path), 160);
        let service = |label, subject, id| Self::Service { label, subject, id };
        let plain = |label| service(label, String::new(), 0);
        Some(Box::new(match kind(c) {
            "messageLocation" | "messageVenue" => {
                let v = &c["venue"];
                let l = v.get("location").unwrap_or(&c["location"]);
                Self::Location {
                    lat: l["latitude"].as_f64()?,
                    lon: l["longitude"].as_f64()?,
                    title: field("/venue/title"),
                    address: field("/venue/address"),
                }
            }
            "messageContact" => Self::Contact {
                name: format!(
                    "{} {}",
                    field("/contact/first_name"),
                    field("/contact/last_name")
                )
                .trim()
                .into(),
                phone: field("/contact/phone_number"),
            },
            "messageDice" => Self::Dice {
                emoji: field("/emoji"),
                value: num("value"),
            },
            "messageCall" => Self::Call {
                reason: match kind(&c["discard_reason"]) {
                    "callDiscardReasonMissed" => "未接",
                    "callDiscardReasonDeclined" | "callDiscardReasonBusy" => "已拒绝",
                    "callDiscardReasonDisconnected" => "连接中断",
                    _ => "",
                },
                duration: num("duration"),
            },
            "messagePinMessage" => service("置顶了消息", String::new(), num("message_id")),
            "messageChatAddMembers" => service(
                "添加了成员",
                format!("{} 人", c["member_user_ids"].as_array().map_or(0, Vec::len)),
                0,
            ),
            "messageChatJoinByLink" => plain("通过邀请链接加入了群聊"),
            "messageChatJoinByRequest" => plain("入群申请已通过"),
            "messageChatDeleteMember" => service("成员离开了群聊", String::new(), num("user_id")),
            "messageChatChangeTitle" => service("修改了群名", field("/title"), 0),
            "messageChatChangePhoto" => plain("更新了群头像"),
            "messageChatDeletePhoto" => plain("移除了群头像"),
            "messageChatSetMessageAutoDeleteTime" => {
                let n = num("message_auto_delete_time");
                if n == 0 {
                    plain("关闭了消息自动删除")
                } else {
                    service("消息自动删除", format!("{n} 秒"), 0)
                }
            }
            "messageForumTopicCreated" => service("创建了话题", field("/name"), 0),
            "messageForumTopicEdited" => service("编辑了话题", field("/name"), 0),
            "messageForumTopicIsClosedToggled" => plain(if c["is_closed"] == true {
                "关闭了话题"
            } else {
                "重新打开了话题"
            }),
            "messageStory" => service("故事", String::new(), num("story_id")),
            "messageInvoice" => service("账单", field("/product_info/title"), num("total_amount")),
            "messageGiveaway" => {
                service("抽奖活动", format!("{} 位获奖者", num("winner_count")), 0)
            }
            "messagePaidMedia" => service("付费媒体", format!("{} 星币", num("star_count")), 0),
            "messageChecklist" => {
                let tasks: Vec<ChecklistTask> = c["checklist"]["tasks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(32)
                    .filter_map(|t| {
                        let id = integer(t.get("id")) as i32;
                        let text = formatted(&t["text"], 128);
                        (!text.is_empty()).then(|| ChecklistTask {
                            id,
                            text,
                            completed: t["completed_by_user_id"].as_i64().is_some_and(|u| u > 0)
                                || t["is_completed"] == true
                                || t["completion_date"].as_i64().is_some_and(|d| d > 0),
                        })
                    })
                    .collect();
                if tasks.is_empty() {
                    service("清单", field("/checklist/title/text"), 0)
                } else {
                    Self::Checklist {
                        title: field("/checklist/title/text"),
                        tasks,
                    }
                }
            }
            "messageGame" => service("游戏", field("/game/title"), 0),
            _ => return None,
        }))
    }
    pub(super) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + match self {
                Self::Location { title, address, .. } => title.capacity() + address.capacity(),
                Self::Contact { name, phone } => name.capacity() + phone.capacity(),
                Self::Dice { emoji, .. } => emoji.capacity(),
                Self::Call { .. } => 0,
                Self::Checklist { title, tasks } => {
                    title.capacity()
                        + tasks.capacity() * std::mem::size_of::<ChecklistTask>()
                        + tasks.iter().map(|t| t.text.capacity()).sum::<usize>()
                }
                Self::Service { subject, .. } => subject.capacity(),
            }
    }
    pub(super) fn display(&self, outgoing: bool) -> String {
        match self {
            Self::Location {
                lat,
                lon,
                title,
                address,
            } => format!("[位置] {title} {address} {lat:.6}, {lon:.6}"),
            Self::Contact { name, phone } => format!("[联系人] {name} {phone}"),
            Self::Dice { emoji, value } => format!("{emoji} 掷出 {value}"),
            Self::Call { reason, duration } => format!(
                "[{}通话] {reason} {}:{:02}",
                if outgoing { "去电" } else { "来电" },
                duration / 60,
                duration % 60
            ),
            Self::Checklist { title, tasks } => {
                let done = tasks.iter().filter(|t| t.completed).count();
                format!("[清单] {title} ({done}/{})", tasks.len())
            }
            Self::Service { label, subject, id } => {
                let _reference = id;
                format!("{label} {subject}").trim_end().into()
            }
        }
    }
}
impl Message {
    pub fn poll(&self) -> Option<&PollInfo> {
        self.info.extras().poll.as_deref()
    }
    pub fn editable_text(&self) -> bool {
        self.info.text_message || self.info.caption_start.is_some()
    }
    pub fn edit_markdown(&self) -> String {
        let start = self.info.caption_start.unwrap_or(0);
        let mut entities = self.info.extras().entities.clone();
        for e in &mut entities {
            e.start = e.start.saturating_sub(start);
            e.end = e.end.saturating_sub(start)
        }
        crate::markdown::to_markdown(&self.text[start..], &entities)
    }
}
pub(super) fn caption_start(c: &Value) -> Option<usize> {
    let prefix = caption_prefix(kind(c))?;
    Some(
        if c["caption"]["text"].as_str().is_some_and(|s| !s.is_empty()) {
            prefix.len()
        } else {
            content_text(Some(c)).len()
        },
    )
}
#[cfg(test)]
#[test]
fn rich_service_and_contact_labels_and_location_links() {
    use serde_json::json;
    let message = |c: Value| parse_message(&json!({"id":1,"content":c})).unwrap();
    for name in [
        "PinMessage",
        "ChatAddMembers",
        "ChatJoinByLink",
        "ChatJoinByRequest",
        "ChatDeleteMember",
        "ChatChangeTitle",
        "ChatChangePhoto",
        "ChatDeletePhoto",
        "ChatSetMessageAutoDeleteTime",
        "ForumTopicCreated",
        "ForumTopicEdited",
        "ForumTopicIsClosedToggled",
        "Story",
        "Invoice",
        "Giveaway",
        "PaidMedia",
        "Checklist",
        "Game",
    ] {
        let m = message(json!({"@type":format!("message{name}")}));
        assert!(m.info.is_service && !m.text.is_empty() && !m.text.contains("message"));
    }
    assert!(
        message(json!({"@type":"messageContact","contact":{"phone_number":"123"}}))
            .text
            .contains("123")
    );
    assert!(
        message(json!({"@type":"messageDice","value":6}))
            .text
            .contains('6')
    );
    assert!(
        message(json!({"@type":"messageCall","duration":70}))
            .text
            .contains("1:10")
    );
    assert!(
        message(json!({"@type":"messageVideoNote","video_note":{"video":{"id":2}}}))
            .media
            .is_some()
    );
    let venue =
        message(json!({"@type":"messageVenue","venue":{"location":{"latitude":1,"longitude":2}}}));
    assert!(
        matches!(&venue.links_and_mentions()[0],LinkItem::Url(s) if s.contains("openstreetmap"))
    );
}
pub(super) fn poll_question(c: &Value) -> String {
    format!("[投票] {}", formatted(&c["poll"]["question"], 512))
}

// Use the complete entity even when nested styling splits a link into runs.
impl super::TextEntity {
    pub fn link(&self, text: &str) -> Option<super::LinkItem> {
        use super::{EntityKind as Kind, LinkItem};
        let raw = text.get(self.start..self.end)?.trim();
        if raw.is_empty() {
            return None;
        }
        let url = match &self.kind {
            Kind::Url if !raw.contains("://") => format!("https://{raw}"),
            Kind::Url => raw.to_owned(),
            Kind::TextUrl(url) => url.clone(),
            Kind::MentionName(id) if *id > 0 => format!("tg://user?id={id}"),
            Kind::Mention if raw.starts_with('@') && raw.len() > 1 => {
                return Some(LinkItem::Mention(raw.chars().take(64).collect()));
            }
            Kind::Hashtag | Kind::Cashtag if raw.starts_with(['#', '$']) && raw.len() > 1 => {
                return Some(LinkItem::Tag(raw.chars().take(256).collect()));
            }
            Kind::EmailAddress if raw.contains('@') && !raw.contains(['?', '#', '%', '&']) => {
                format!("mailto:{raw}")
            }
            Kind::PhoneNumber => {
                let number: String = raw
                    .chars()
                    .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '(' | ')'))
                    .collect();
                let digits = number.strip_prefix('+').unwrap_or(&number);
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                format!("tel:{number}")
            }
            _ => return None,
        };
        let valid = crate::text::web_url(&url)
            || (url.len() <= crate::text::MAX_WEB_URL_BYTES
                && ["tg://", "mailto:", "tel:"]
                    .iter()
                    .any(|prefix| url.starts_with(prefix))
                && !url.contains(|ch: char| ch.is_whitespace() || ch.is_control()));
        valid.then_some(LinkItem::Url(url))
    }
}

#[test]
fn rich_entity_targets_keep_offsets_and_safe_schemes() {
    let make = |kind: EntityKind, s: &str| {
        TextEntity {
            start: 0,
            end: s.len(),
            kind,
        }
        .link(s)
    };
    for (kind, label, url) in [
        (EntityKind::Url, "example.org/q", "https://example.org/q"),
        (EntityKind::MentionName(99), "阿叶", "tg://user?id=99"),
        (
            EntityKind::EmailAddress,
            "a+b@work.com",
            "mailto:a+b@work.com",
        ),
        (
            EntityKind::PhoneNumber,
            "+1 (222) 333-4444",
            "tel:+12223334444",
        ),
    ] {
        assert_eq!(make(kind, label), Some(LinkItem::Url(url.to_owned())));
    }
    assert_eq!(
        make(EntityKind::TextUrl("file:///tmp/x".into()), "点我"),
        None
    );
    assert_eq!(make(EntityKind::PhoneNumber, "+1;23"), None);
    assert_eq!(make(EntityKind::EmailAddress, "a@b.com?bcc=x"), None);
    let content = serde_json::json!({"@type":"messageText","text":{"text":"😀阿叶 0:42","entities":[
        {"offset":0,"length":2,"type":{"@type":"textEntityTypeCustomEmoji","custom_emoji_id":"960"}},
        {"offset":2,"length":2,"type":{"@type":"textEntityTypeMentionName","user_id":"99"}},
        {"offset":5,"length":4,"type":{"@type":"textEntityTypeMediaTimestamp","media_timestamp":42}}]}});
    let entities = parse_entities(Some(&content), "😀阿叶 0:42");
    assert_eq!(entities[0].kind, EntityKind::CustomEmoji(960));
    assert_eq!(entities[1].kind, EntityKind::MentionName(99));
    assert_eq!(entities[2].kind, EntityKind::MediaTimestamp(42));
}

#[test]
fn rich_inline_emoji_fetches_metadata_once_and_only_caches_small_stills() {
    let mut store = Store::default();
    store.messages.push(crate::markdown::preview(
        "[🌿](tg://emoji?id=91) [😀](tg://emoji?id=92) [🐱](tg://emoji?id=93)",
    ));
    let (_, request) = store.custom_emoji_request(&[91]).unwrap();
    assert_eq!(
        request["custom_emoji_ids"],
        serde_json::json!(["91", "92", "93"])
    );
    assert!(store.custom_emoji_request(&[]).is_none());
    store.apply(&serde_json::json!({"@type":"stickers", "@extra":"custom-emoji-stickers", "stickers":[
        {"emoji":"🌿", "full_type":{"custom_emoji_id":"91"}, "thumbnail":{"file":{"id":101}}},
        {"emoji":"😀", "full_type":{"custom_emoji_id":"92"}, "thumbnail":{"file":{"id":102,"size":524289}}},
        {"emoji":"🐱", "full_type":{"custom_emoji_id":"93"}, "thumbnail":{"format":{"@type":"thumbnailFormatWebm"},"file":{"id":103}}}
    ]}));
    assert_eq!(store.emoji_thumbnail(91), Some(101));
    assert_eq!(store.emoji_thumbnail(92), None);
    assert_eq!(store.emoji_thumbnail(93), None);
    assert_eq!(store.custom_emoji(93), Some("🐱"));
    assert!(store.custom_emoji_request(&[]).is_none());
    for id in 1000..1512 {
        store.save_custom_emoji(id, "🌿".into());
    }
    assert!(store.emoji_thumbnail(91).is_none());
    assert!(store.avatar_file(101).is_none());
}

#[test]
fn rich_spoiler_survives_search_and_quote_projections() {
    let text = crate::markdown::formatted_text("😀开始||隐藏**内容**||结束");
    let value = serde_json::json!({"id":1,"content":{"@type":"messageText","text":text},
        "reply_to":{"@type":"messageReplyToMessage","message_id":12,"quote":{"text":text}}});
    let m = parse_message(&value).unwrap();
    let expected = "😀开始██结束";
    assert_eq!(m.snippet(0, 100), expected);
    assert_eq!(search_message_preview(&value), expected);
    assert_eq!(m.info.extras().reply.as_ref().unwrap().excerpt, expected);
}

#[test]
fn rich_checklist_parses_tasks_and_tracks_completion_state() {
    let value = serde_json::json!({
        "id": 77,
        "content": {
            "@type": "messageChecklist",
            "checklist": {
                "title": {"text": "1.0 发布清单"},
                "tasks": [
                    {"id": 1, "text": {"text": "补齐语音通话信令"}, "is_completed": true},
                    {"id": 2, "text": {"text": "验证代码签名与公证"}, "is_completed": false}
                ]
            }
        }
    });
    let m = parse_message(&value).unwrap();
    let Some(Detail::Checklist { title, tasks }) = m.info.extras().detail.as_deref() else {
        panic!("expected Detail::Checklist");
    };
    assert_eq!(title, "1.0 发布清单");
    assert_eq!(tasks.len(), 2);
    assert!(tasks[0].completed);
    assert!(!tasks[1].completed);
    assert!(m.info.extras().detail.as_ref().unwrap().bytes() > 0);
}
