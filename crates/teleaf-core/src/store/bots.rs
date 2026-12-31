use super::*;

pub const MAX_BOT_COMMANDS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotCommand {
    pub command: String,
    pub description: String,
    pub bot_user_id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuWebApp {
    pub text: String,
    pub url: String,
    pub bot_user_id: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ReplyButtonKind {
    #[default]
    Text,
    RequestPhoneNumber,
    RequestPoll {
        force_regular: bool,
        force_quiz: bool,
    },
    WebApp(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplyButton {
    pub text: String,
    pub kind: ReplyButtonKind,
}

#[derive(Clone, Default)]
pub struct Keyboard {
    pub rows: Vec<Vec<ReplyButton>>,
    pub placeholder: String,
    pub resize: bool,
    pub one_time: bool,
    pub hidden: bool,
    pub selected: usize,
    pub focused: bool,
    pub force: bool,
}

impl Chat {
    pub fn set_markup_id(&mut self, id: i64) {
        if self.markup_id != id {
            self.keyboard = None;
            self.markup_id = id;
            self.markup_requested = false;
        }
    }

    pub fn apply_markup(&mut self, id: i64, markup: &Value) {
        match kind(markup) {
            "replyMarkupRemoveKeyboard" => self.set_markup_id(0),
            "replyMarkupShowKeyboard" | "replyMarkupForceReply" => {
                let force = kind(markup) == "replyMarkupForceReply";
                let rows = markup["rows"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(8)
                    .filter_map(|row| {
                        let buttons: Vec<ReplyButton> = row
                            .as_array()?
                            .iter()
                            .take(6)
                            .filter_map(|b| {
                                let text = bounded_text(b.get("text"), 48);
                                if text.is_empty() {
                                    return None;
                                }
                                let btype = &b["type"];
                                let kind = match kind(btype) {
                                    "" | "keyboardButtonTypeText" => ReplyButtonKind::Text,
                                    "keyboardButtonTypeRequestPhoneNumber" => {
                                        ReplyButtonKind::RequestPhoneNumber
                                    }
                                    "keyboardButtonTypeRequestPoll" => {
                                        ReplyButtonKind::RequestPoll {
                                            force_regular: btype["force_regular"] == true,
                                            force_quiz: btype["force_quiz"] == true,
                                        }
                                    }
                                    "keyboardButtonTypeWebApp" => {
                                        let url = link_url(
                                            btype.get("url"),
                                            crate::text::MAX_WEB_URL_BYTES,
                                        );
                                        if url.is_empty() {
                                            return None;
                                        }
                                        ReplyButtonKind::WebApp(url)
                                    }
                                    _ => return None,
                                };
                                Some(ReplyButton { text, kind })
                            })
                            .collect();
                        (!buttons.is_empty()).then_some(buttons)
                    })
                    .collect();
                self.set_markup_id(id);
                self.keyboard = Some(Box::new(Keyboard {
                    rows,
                    force,
                    one_time: markup["one_time"] == true,
                    resize: markup["resize_keyboard"] == true,
                    placeholder: bounded_text(markup.get("input_field_placeholder"), 64),
                    ..Default::default()
                }));
            }
            _ => {}
        }
    }

    pub fn cache_commands(&mut self, info: &Value, bot_user_id: i64) {
        let bot_info = &info["bot_info"];
        if bot_info.is_null() {
            return;
        }
        self.bot_commands = bot_info["commands"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_BOT_COMMANDS)
            .filter_map(|item| {
                let command = bounded_text(item.get("command"), 32);
                (!command.is_empty()).then(|| BotCommand {
                    command,
                    description: bounded_text(item.get("description"), 96),
                    bot_user_id,
                })
            })
            .collect();
        let menu = &bot_info["menu_button"];
        if kind(menu) == "botMenuButton" || menu.get("url").and_then(Value::as_str).is_some() {
            let url = link_url(menu.get("url"), crate::text::MAX_WEB_URL_BYTES);
            let text = bounded_text(menu.get("text"), 48);
            self.menu_web_app = (!url.is_empty()).then(|| MenuWebApp {
                text: if text.is_empty() {
                    "打开应用".into()
                } else {
                    text
                },
                url,
                bot_user_id,
            });
        }
    }

    pub fn cache_group_commands(&mut self, info: &Value) {
        let Some(groups) = info["bot_commands"].as_array() else {
            return;
        };
        let mut out = Vec::new();
        for entry in groups {
            let bot_user_id = integer(entry.get("bot_user_id"));
            for item in entry["commands"].as_array().into_iter().flatten() {
                if out.len() >= MAX_BOT_COMMANDS {
                    break;
                }
                let command = bounded_text(item.get("command"), 32);
                if !command.is_empty() {
                    out.push(BotCommand {
                        command,
                        description: bounded_text(item.get("description"), 96),
                        bot_user_id,
                    });
                }
            }
            if out.len() >= MAX_BOT_COMMANDS {
                break;
            }
        }
        self.bot_commands = out;
    }

    pub fn has_multiple_bots(&self) -> bool {
        let mut first = 0i64;
        for cmd in &self.bot_commands {
            if cmd.bot_user_id <= 0 {
                continue;
            }
            if first == 0 {
                first = cmd.bot_user_id;
            } else if first != cmd.bot_user_id {
                return true;
            }
        }
        false
    }
}

impl Store {
    pub fn bot_chat(&self) -> bool {
        self.active_chat
            .and_then(|id| self.chat(id))
            .and_then(|chat| match chat.peer {
                Some(ChatPeer::Private(user)) => self.sender_names.get(&Sender::User(user)),
                _ => None,
            })
            .is_some_and(|m| m.bot)
    }

    pub fn sender_is_bot(&self, user_id: i64) -> bool {
        self.sender_names
            .get(&Sender::User(user_id))
            .is_some_and(|m| m.bot)
    }

    pub fn sender_username(&self, user_id: i64) -> &str {
        self.sender_names
            .get(&Sender::User(user_id))
            .map(|m| m.username.trim_start_matches('@'))
            .unwrap_or("")
    }

    pub fn user_by_username(&self, handle: &str) -> Option<(i64, bool)> {
        let needle = handle.trim_start_matches('@');
        if needle.is_empty() {
            return None;
        }
        self.sender_names.iter().find_map(|(sender, meta)| {
            let Sender::User(id) = *sender else {
                return None;
            };
            meta.username
                .trim_start_matches('@')
                .eq_ignore_ascii_case(needle)
                .then_some((id, meta.bot))
        })
    }

    pub fn handle(&self, sender: Sender) -> Option<&str> {
        let name = match sender {
            Sender::User(_) => self.sender_names.get(&sender)?.username.as_str(),
            Sender::Chat(id) => self.chat(id)?.username.as_str(),
        };
        (!name.is_empty()).then_some(name.trim_start_matches('@'))
    }

    /// Collects bounded known user IDs from the active chat's messages and recent senders.
    pub fn local_mention_users(&self) -> Vec<i64> {
        let mut out = Vec::new();
        for sender in self
            .messages
            .iter()
            .rev()
            .filter_map(|m| m.sender)
            .chain(self.recent_senders.iter().rev().copied())
        {
            let Sender::User(id) = sender else {
                continue;
            };
            if id > 0 && !out.contains(&id) {
                out.push(id);
                if out.len() >= 64 {
                    break;
                }
            }
        }
        out
    }

    pub fn mentions(&self, prefix: &str) -> Vec<(String, String)> {
        let mut items = Vec::new();
        let needle = prefix.to_lowercase();
        for id in self.local_mention_users() {
            let sender = Sender::User(id);
            let Some(handle) = self.handle(sender) else {
                continue;
            };
            let name = self
                .sender_names
                .get(&sender)
                .and_then(|s| s.name.as_deref())
                .unwrap_or("");
            if handle.to_lowercase().starts_with(&needle)
                || name.to_lowercase().starts_with(&needle)
            {
                let token = format!("@{handle}");
                if !items.iter().any(|(s, _)| *s == token) {
                    items.push((token, name.to_owned()));
                    if items.len() == 6 {
                        break;
                    }
                }
            }
        }
        items
    }
}
