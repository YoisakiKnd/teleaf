use super::*;

#[derive(Clone, Default)]
pub struct Keyboard {
    pub rows: Vec<Vec<String>>,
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
                        let buttons: Vec<_> = row
                            .as_array()?
                            .iter()
                            .take(6)
                            .filter(|b| matches!(kind(&b["type"]), "" | "keyboardButtonTypeText"))
                            .map(|b| bounded_text(b.get("text"), 48))
                            .filter(|s| !s.is_empty())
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
    pub fn cache_commands(&mut self, info: &Value) {
        self.bot_commands = info["bot_info"]["commands"]
            .as_array()
            .into_iter()
            .flatten()
            .take(32)
            .filter_map(|item| {
                let name = bounded_text(item.get("command"), 32);
                (!name.is_empty()).then(|| (name, bounded_text(item.get("description"), 96)))
            })
            .collect();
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
    pub fn handle(&self, sender: Sender) -> Option<&str> {
        let name = match sender {
            Sender::User(_) => self.sender_names.get(&sender)?.username.as_str(),
            Sender::Chat(id) => self.chat(id)?.username.as_str(),
        };
        (!name.is_empty()).then_some(name.trim_start_matches('@'))
    }
    pub fn mentions(&self, prefix: &str) -> Vec<(String, String)> {
        let mut items = Vec::new();
        for sender in self
            .messages
            .iter()
            .rev()
            .filter_map(|m| m.sender)
            .chain(self.recent_senders.iter().rev().copied())
        {
            let Some(handle) = self.handle(sender) else {
                continue;
            };
            let name = self
                .sender_names
                .get(&sender)
                .and_then(|s| s.name.as_deref())
                .unwrap_or("");
            if handle.to_lowercase().starts_with(prefix) || name.to_lowercase().starts_with(prefix)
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
