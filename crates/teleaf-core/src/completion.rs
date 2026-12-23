//! Event-driven completion and bot reply keyboard. No history or result cache.
use crate::{
    CoreState, InputMode, TdWorker, actions, send_request, store::Keyboard, text, text::EditKey,
};
use serde_json::json;
#[derive(Default)]
pub struct State {
    pub selected: usize,
    dismissed: bool,
}
const COMMON: &[(&str, &str)] = &[
    ("start", "开始"),
    ("help", "帮助"),
    ("settings", "设置"),
    ("cancel", "取消"),
    ("menu", "菜单"),
    ("stop", "停止"),
];
const EMOJI: &str = "thumbsup👍 thumbsdown👎 heart❤️ joy😂 fire🔥 tada🎉 clap👏 pray🙏 thinking🤔 check✅ cross❌ smile😊 grin😁 laugh🤣 wink😉 blush☺️ happy😄 sad😢 cry😭 sob😭 angry😠 rage😡 cool😎 love😍 kiss😘 hugs🤗 sleepy😴 sweat😅 rofl🤣 eyes👀 wave👋 ok👌 victory✌️ muscle💪 handshake🤝 raisedhands🙌 point👉 brokenheart💔 purpleheart💜 blueheart💙 greenheart💚 yellowheart💛 sparkle✨ star⭐ sun☀️ moon🌙 cloud☁️ rain🌧️ snow❄️ lightning⚡ rainbow🌈 flower🌸 rose🌹 gift🎁 cake🎂 coffee☕ tea🍵 beer🍺 pizza🍕 apple🍎 cat🐱 dog🐶 panda🐼 monkey🐵 rocket🚀 plane✈️ car🚗 home🏠 earth🌍 computer💻 phone📱 camera📷 music🎵 bell🔔 warning⚠️ question❓ idea💡 hundred💯 rainbowflag🏳️‍🌈 party🥳 skull💀 clown🤡 poop💩";
impl CoreState {
    fn token(&self) -> Option<(usize, &str)> {
        if self.completion.dismissed
            || !self.composer_focus
            || !matches!(
                self.input_mode,
                InputMode::Send | InputMode::Reply(_) | InputMode::Edit(_)
            )
            || self.has_overlay()
            || self.keyboard().is_some_and(|k| k.focused)
        {
            return None;
        }
        let end = text::cursor(&self.draft, self.draft_cursor);
        let left = &self.draft[..end];
        let start = left
            .char_indices()
            .rev()
            .take(66)
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let token = &left[start..];
        (token.len() <= 256 && !token.is_empty()).then_some((start, token))
    }
    pub fn suggestions(&self) -> Vec<(String, String)> {
        let Some((start, token)) = self.token() else {
            return vec![];
        };
        let Some(prefix) = token.get(1..) else {
            return vec![];
        };
        let prefix = prefix.to_lowercase();
        match token.as_bytes()[0] {
            b'@' => self.store.mentions(&prefix),
            b'/' if start == 0 => {
                let commands = self
                    .store
                    .active_chat
                    .and_then(|id| self.store.chat(id))
                    .map(|c| c.bot_commands.as_slice())
                    .unwrap_or_default();
                if commands.is_empty() {
                    COMMON
                        .iter()
                        .filter(|(s, _)| s.starts_with(&prefix))
                        .map(|(s, d)| (format!("/{s}"), d.to_string()))
                        .collect()
                } else {
                    commands
                        .iter()
                        .filter(|(s, _)| s.starts_with(&prefix))
                        .take(6)
                        .map(|(s, d)| (format!("/{s}"), d.clone()))
                        .collect()
                }
            }
            b':' if prefix.len() >= 2 => EMOJI
                .split_whitespace()
                .filter(|s| s.starts_with(&prefix))
                .take(6)
                .filter_map(|s| {
                    let (name, symbol) = s.split_at(s.find(|c: char| !c.is_ascii())?);
                    Some((symbol.to_owned(), format!(":{name}:")))
                })
                .collect(),
            _ => vec![],
        }
    }
    pub fn accept_completion(&mut self, i: usize) {
        let Some((start, _)) = self.token() else {
            return;
        };
        let Some((mut insert, _)) = self.suggestions().into_iter().nth(i) else {
            return;
        };
        let end = text::cursor(&self.draft, self.draft_cursor);
        if insert.starts_with(['@', '/']) && !self.draft[end..].starts_with(char::is_whitespace) {
            insert.push(' ');
        }
        self.draft.replace_range(start..end, &insert);
        self.draft_cursor = start + insert.len();
        self.completion = Default::default();
    }
    pub fn completion_key(&mut self, code: EditKey) -> bool {
        if !matches!(
            code,
            EditKey::Up | EditKey::Down | EditKey::Enter | EditKey::Tab | EditKey::Esc
        ) {
            self.completion = Default::default();
            return false;
        }
        let n = self.suggestions().len();
        if n == 0 {
            return false;
        }
        let i = self.completion.selected.min(n - 1);
        match code {
            EditKey::Up => self.completion.selected = (i + n - 1) % n,
            EditKey::Down => self.completion.selected = (i + 1) % n,
            EditKey::Esc => self.completion.dismissed = true,
            _ => self.accept_completion(i),
        }
        true
    }
    pub fn keyboard(&self) -> Option<&Keyboard> {
        self.store
            .chat(self.store.active_chat?)?
            .keyboard
            .as_deref()
    }
    fn keyboard_mut(&mut self) -> Option<&mut Keyboard> {
        self.store
            .chat_mut_by_id(self.store.active_chat?)?
            .keyboard
            .as_deref_mut()
    }
    pub fn focus_force_reply(&mut self) {
        if !self.has_overlay()
            && !self.show_search
            && self.multi_select.is_empty()
            && self.draft.is_empty()
            && matches!(self.input_mode, InputMode::Off | InputMode::Send)
            && let Some(chat) = self.store.active_chat.and_then(|id| self.store.chat(id))
            && chat.keyboard.as_ref().is_some_and(|k| k.force)
        {
            self.input_mode = InputMode::Reply(chat.markup_id);
            self.reply_quote = None;
            self.focus_messages = true;
            self.composer_focus = true;
        }
    }
    pub fn toggle_keyboard(&mut self) {
        if let Some(k) = self.keyboard_mut() {
            k.hidden = !k.hidden;
            k.focused = !k.hidden;
        }
    }
    pub fn send_button(&mut self, worker: &TdWorker, i: usize) {
        let Some(chat) = self.store.active_chat else {
            return;
        };
        let Some(label) = self
            .keyboard()
            .filter(|k| !k.hidden)
            .and_then(|k| k.rows.iter().flatten().nth(i))
            .cloned()
        else {
            return;
        };
        let mut req = actions::send_text(chat, String::new(), None, None);
        req["input_message_content"]["text"] =
            json!({"@type":"formattedText","text":label,"entities":[]});
        req["input_message_content"]["clear_draft"] = json!(false);
        if send_request(self, worker, req)
            && let Some(k) = self.keyboard_mut()
        {
            k.hidden = k.one_time;
            k.focused = false;
        }
    }
    pub fn keyboard_key(&mut self, worker: &TdWorker, code: EditKey) -> bool {
        if !self.multi_select.is_empty()
            || matches!(
                self.input_mode,
                InputMode::Search | InputMode::React(_) | InputMode::Edit(_)
            )
        {
            return false;
        }
        let Some(k) = self.keyboard_mut().filter(|k| !k.rows.is_empty()) else {
            return false;
        };
        if code == EditKey::KeyboardShortcut {
            k.hidden = k.focused;
            k.focused = !k.focused;
            return true;
        }
        if !k.focused {
            return false;
        }
        let n = k.rows.iter().map(Vec::len).sum::<usize>();
        let i = k.selected;
        match code {
            EditKey::Left | EditKey::Up => k.selected = (i + n - 1) % n,
            EditKey::Right | EditKey::Down | EditKey::Tab => k.selected = (i + 1) % n,
            EditKey::Enter => self.send_button(worker, i),
            EditKey::Esc => k.focused = false,
            _ => {
                k.focused = false;
                return false;
            }
        }
        true
    }
}
