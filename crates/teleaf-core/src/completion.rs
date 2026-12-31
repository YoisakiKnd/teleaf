//! Event-driven bounded composer popup: @mentions, @bot inline queries, /commands, :emoji, and reply keyboards.
use crate::{
    CoreState, InputMode, TdWorker, actions, send_request,
    store::{AvatarFile, ChatPeer, Keyboard, ReplyButtonKind, Sender, integer, unix_now},
    text,
    text::EditKey,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

pub const MAX_MENTION_CANDIDATES: usize = 32;
pub const MAX_COMMAND_CANDIDATES: usize = 64;
pub const MAX_INLINE_RESULTS: usize = 32;
pub const MAX_EMOJI_CANDIDATES: usize = 12;
const MAX_BOT_CACHE: usize = 16;
const MENTION_DEBOUNCE: Duration = Duration::from_millis(200);
const INLINE_DEBOUNCE: Duration = Duration::from_millis(250);

const EMOJI: &str = "thumbsup👍 thumbsdown👎 heart❤️ joy😂 fire🔥 tada🎉 clap👏 pray🙏 thinking🤔 check✅ cross❌ smile😊 grin😁 laugh🤣 wink😉 blush☺️ happy😄 sad😢 cry😭 sob😭 angry😠 rage😡 cool😎 love😍 kiss😘 hugs🤗 sleepy😴 sweat😅 rofl🤣 eyes👀 wave👋 ok👌 victory✌️ muscle💪 handshake🤝 raisedhands🙌 point👉 brokenheart💔 purpleheart💜 blueheart💙 greenheart💚 yellowheart💛 sparkle✨ star⭐ sun☀️ moon🌙 cloud☁️ rain🌧️ snow❄️ lightning⚡ rainbow🌈 flower🌸 rose🌹 gift🎁 cake🎂 coffee☕ tea🍵 beer🍺 pizza🍕 apple🍎 cat🐱 dog🐶 panda🐼 monkey🐵 rocket🚀 plane✈️ car🚗 home🏠 earth🌍 computer💻 phone📱 camera📷 music🎵 bell🔔 warning⚠️ question❓ idea💡 hundred💯 rainbowflag🏳️‍🌈 party🥳 skull💀 clown🤡 poop💩";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberRole {
    Creator,
    Administrator,
    Bot,
    Member,
}

impl MemberRole {
    pub fn badge(self) -> Option<&'static str> {
        match self {
            Self::Creator => Some("群主"),
            Self::Administrator => Some("管理员"),
            Self::Bot => Some("Bot"),
            Self::Member => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCandidate {
    pub user_id: i64,
    pub name: String,
    pub username: String,
    pub avatar_file_id: Option<i32>,
    pub role: MemberRole,
    pub online: bool,
}

impl MentionCandidate {
    /// Returns `@username` if available, else Markdown `[name](tg://user?id=<id>)`
    /// which `markdown::formatted_text` encodes as `textEntityTypeMentionName`.
    pub fn insert_token(&self) -> String {
        if !self.username.is_empty() {
            format!("@{}", self.username)
        } else {
            let safe = sanitize_mention_name(&self.name);
            format!("[{safe}](tg://user?id={})", self.user_id)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandCandidate {
    pub command: String,
    pub insert: String,
    pub description: String,
    pub bot_user_id: i64,
    pub bot_username: String,
    pub bot_avatar_file_id: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiCandidate {
    pub emoji: String,
    pub shortcode: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InlineLayout {
    #[default]
    List,
    Grid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineButtonAction {
    StartBot { parameter: String },
    WebApp { url: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineResultsButton {
    pub text: String,
    pub action: InlineButtonAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineResultKind {
    Article,
    Photo,
    Animation,
    Sticker,
    Document,
    Audio,
    Video,
    Voice,
    Location,
    Venue,
    Contact,
    Game,
}

impl InlineResultKind {
    pub fn is_visual(self) -> bool {
        matches!(self, Self::Photo | Self::Animation | Self::Sticker)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Article => "文章",
            Self::Photo => "图片",
            Self::Animation => "GIF",
            Self::Sticker => "贴纸",
            Self::Document => "文件",
            Self::Audio => "音频",
            Self::Video => "视频",
            Self::Voice => "语音",
            Self::Location => "位置",
            Self::Venue => "地点",
            Self::Contact => "联系人",
            Self::Game => "游戏",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineResultItem {
    pub id: String,
    pub kind: InlineResultKind,
    pub title: String,
    pub description: String,
    pub thumb_file_id: Option<i32>,
    pub emoji: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineBotSession {
    pub bot_user_id: i64,
    pub bot_username: String,
    pub query: String,
    pub inline_query_id: i64,
    pub results: Vec<InlineResultItem>,
    pub next_offset: String,
    pub button: Option<InlineResultsButton>,
    pub layout: InlineLayout,
    pub loading: bool,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopupMode {
    Mentions {
        query: String,
        loading: bool,
        items: Vec<MentionCandidate>,
    },
    InlineBot(InlineBotSession),
    Commands {
        query: String,
        from_menu: bool,
        items: Vec<CommandCandidate>,
    },
    Emoji {
        query: String,
        items: Vec<EmojiCandidate>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerPopup {
    pub mode: PopupMode,
}

impl ComposerPopup {
    pub fn len(&self) -> usize {
        match &self.mode {
            PopupMode::Mentions { items, .. } => items.len(),
            PopupMode::InlineBot(s) => s.results.len(),
            PopupMode::Commands { items, .. } => items.len(),
            PopupMode::Emoji { items, .. } => items.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn title(&self) -> String {
        match &self.mode {
            PopupMode::Mentions { loading, .. } => {
                if *loading {
                    "提及成员 · 搜索中…".into()
                } else {
                    "提及成员".into()
                }
            }
            PopupMode::InlineBot(s) => {
                if s.loading {
                    format!("@{} · 正在查询…", s.bot_username)
                } else {
                    format!("@{} · 行内结果", s.bot_username)
                }
            }
            PopupMode::Commands { .. } => "机器人命令".into(),
            PopupMode::Emoji { .. } => "表情符号".into(),
        }
    }
}

#[derive(Clone, Debug)]
struct RemoteMember {
    user_id: i64,
    role: MemberRole,
}

#[derive(Default)]
pub struct State {
    pub selected: usize,
    pub dismissed: bool,
    pub command_menu_open: bool,
    mention_chat: Option<i64>,
    mention_query: String,
    mention_deadline: Option<Instant>,
    mention_pending: Option<String>,
    remote_members: Vec<RemoteMember>,
    pending_member_users: VecDeque<i64>,
    bot_cache: VecDeque<(String, Option<i64>)>,
    resolve_pending: Option<(String, String)>,
    resolve_deadline: Option<(String, Instant)>,
    inline_chat: Option<i64>,
    inline_bot_id: i64,
    inline_bot_username: String,
    inline_query: String,
    inline_query_id: i64,
    inline_deadline: Option<Instant>,
    inline_pending: Option<(String, bool)>,
    inline_results: Vec<InlineResultItem>,
    inline_next_offset: String,
    inline_button: Option<InlineResultsButton>,
    inline_failed: bool,
    inline_layout: InlineLayout,
    webapp_pending: Option<String>,
    start_bot_pending: Option<(String, i64, String)>,
    phone_share_pending: Option<(String, i64)>,
}

impl State {
    pub fn reset_interaction(&mut self) {
        self.selected = 0;
        self.dismissed = false;
        self.command_menu_open = false;
    }

    pub fn clear_chat_scope(&mut self) {
        self.selected = 0;
        self.dismissed = false;
        self.command_menu_open = false;
        self.mention_chat = None;
        self.mention_query.clear();
        self.mention_deadline = None;
        self.mention_pending = None;
        self.remote_members.clear();
        self.pending_member_users.clear();
        self.clear_inline();
    }

    fn clear_inline(&mut self) {
        self.resolve_pending = None;
        self.resolve_deadline = None;
        self.inline_chat = None;
        self.inline_bot_id = 0;
        self.inline_bot_username.clear();
        self.inline_query.clear();
        self.inline_query_id = 0;
        self.inline_deadline = None;
        self.inline_pending = None;
        self.inline_results.clear();
        self.inline_next_offset.clear();
        self.inline_button = None;
        self.inline_failed = false;
        self.inline_layout = InlineLayout::List;
    }

    fn cache_bot(&mut self, handle_lower: String, bot_id: Option<i64>) {
        self.bot_cache.retain(|(h, _)| h != &handle_lower);
        if self.bot_cache.len() >= MAX_BOT_CACHE {
            self.bot_cache.pop_front();
        }
        self.bot_cache.push_back((handle_lower, bot_id));
    }

    fn cached_bot(&self, handle_lower: &str) -> Option<Option<i64>> {
        self.bot_cache
            .iter()
            .find(|(h, _)| h == handle_lower)
            .map(|(_, id)| *id)
    }
}

fn sanitize_mention_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !matches!(c, '[' | ']' | '\n' | '\r' | '\\'))
        .take(64)
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        "用户".into()
    } else {
        trimmed.to_owned()
    }
}

fn valid_username(s: &str) -> bool {
    (3..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Parses `@<bot_username> <query>` at the start of the composer draft.
fn parse_inline_bot_prompt(draft: &str, cursor: usize) -> Option<(&str, &str)> {
    let end = text::cursor(draft, cursor);
    let left = &draft[..end];
    if left.contains('\n') || !left.starts_with('@') {
        return None;
    }
    let rest = &left[1..];
    let space = rest.find(' ')?;
    let handle = &rest[..space];
    if !valid_username(handle) {
        return None;
    }
    let query = &rest[space + 1..];
    (query.len() <= 256).then_some((handle, query))
}

fn bounded_str(v: Option<&Value>, limit: usize) -> String {
    v.and_then(Value::as_str)
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn parse_thumb_file(v: &Value) -> Option<AvatarFile> {
    let file = v
        .get("thumbnail")
        .and_then(|t| t.get("file"))
        .or_else(|| v.pointer("/photo/sizes/0/photo"))
        .or_else(|| v.pointer("/sticker/thumbnail/file"))
        .or_else(|| {
            (v.pointer("/sticker/format/@type").and_then(Value::as_str)
                == Some("stickerFormatWebp"))
            .then(|| v.pointer("/sticker/sticker"))
            .flatten()
        })
        .or_else(|| v.pointer("/animation/thumbnail/file"))
        .or_else(|| v.pointer("/video/thumbnail/file"))
        .or_else(|| v.pointer("/document/thumbnail/file"))?;
    let file_id = i32::try_from(integer(file.get("id"))).ok()?;
    if file_id <= 0 {
        return None;
    }
    let path = file
        .pointer("/local/path")
        .and_then(Value::as_str)
        .filter(|s| {
            !s.is_empty()
                && file.pointer("/local/is_downloading_completed") == Some(&Value::Bool(true))
        })
        .map(str::to_owned);
    Some(AvatarFile { file_id, path })
}

fn parse_inline_result(v: &Value) -> Option<(InlineResultItem, Option<AvatarFile>)> {
    let id = bounded_str(v.get("id"), 64);
    if id.is_empty() {
        return None;
    }
    let kind = match v["@type"].as_str().unwrap_or_default() {
        "inlineQueryResultArticle" => InlineResultKind::Article,
        "inlineQueryResultPhoto" => InlineResultKind::Photo,
        "inlineQueryResultAnimation" => InlineResultKind::Animation,
        "inlineQueryResultSticker" => InlineResultKind::Sticker,
        "inlineQueryResultDocument" => InlineResultKind::Document,
        "inlineQueryResultAudio" => InlineResultKind::Audio,
        "inlineQueryResultVideo" => InlineResultKind::Video,
        "inlineQueryResultVoiceNote" => InlineResultKind::Voice,
        "inlineQueryResultLocation" => InlineResultKind::Location,
        "inlineQueryResultVenue" => InlineResultKind::Venue,
        "inlineQueryResultContact" => InlineResultKind::Contact,
        "inlineQueryResultGame" => InlineResultKind::Game,
        _ => InlineResultKind::Article,
    };
    let title = {
        let primary = bounded_str(
            v.get("title")
                .or_else(|| v.pointer("/venue/title"))
                .or_else(|| v.pointer("/audio/title"))
                .or_else(|| v.pointer("/document/file_name"))
                .or_else(|| v.pointer("/game/title"))
                .or_else(|| v.pointer("/contact/first_name")),
            128,
        );
        if primary.is_empty() {
            kind.label().to_owned()
        } else {
            primary
        }
    };
    let description = bounded_str(
        v.get("description")
            .or_else(|| v.pointer("/venue/address"))
            .or_else(|| v.pointer("/audio/performer"))
            .or_else(|| v.pointer("/contact/phone_number"))
            .or_else(|| v.pointer("/game/short_name")),
        160,
    );
    let emoji = bounded_str(v.pointer("/sticker/emoji"), 16);
    let thumb = parse_thumb_file(v);
    let item = InlineResultItem {
        id,
        kind,
        title,
        description,
        thumb_file_id: thumb.as_ref().map(|f| f.file_id),
        emoji,
    };
    Some((item, thumb))
}

fn parse_inline_button(v: &Value) -> Option<InlineResultsButton> {
    if v.is_null() {
        return None;
    }
    let text = bounded_str(v.get("text"), 64);
    if text.is_empty() {
        return None;
    }
    let btype = &v["type"];
    let action = match btype["@type"].as_str().unwrap_or_default() {
        "inlineQueryResultsButtonTypeStartBot" => InlineButtonAction::StartBot {
            parameter: bounded_str(btype.get("parameter"), 128),
        },
        "inlineQueryResultsButtonTypeWebApp" => {
            let url = btype["url"].as_str().unwrap_or_default();
            if !url.starts_with("https://") || !crate::text::web_url(url) {
                return None;
            }
            InlineButtonAction::WebApp {
                url: url.to_owned(),
            }
        }
        _ => return None,
    };
    Some(InlineResultsButton { text, action })
}

fn member_role_from_status(status: &Value, is_bot: bool) -> MemberRole {
    match status["@type"].as_str().unwrap_or_default() {
        "chatMemberStatusCreator" => MemberRole::Creator,
        "chatMemberStatusAdministrator" => MemberRole::Administrator,
        _ if is_bot => MemberRole::Bot,
        _ => MemberRole::Member,
    }
}

impl CoreState {
    pub fn chat_has_commands(&self) -> bool {
        self.store
            .active_chat
            .and_then(|id| self.store.chat(id))
            .is_some_and(|c| !c.bot_commands.is_empty())
    }

    pub fn completion_deadline(&self) -> Option<Instant> {
        [
            self.completion.mention_deadline,
            self.completion.resolve_deadline.as_ref().map(|(_, at)| *at),
            self.completion.inline_deadline,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn clear_completion_chat(&mut self) {
        self.completion.clear_chat_scope();
        self.store.clear_inline_thumbnails();
    }

    pub fn toggle_command_menu(&mut self, worker: &TdWorker) -> bool {
        let Some(chat_id) = self.store.active_chat else {
            return false;
        };
        if self.completion.command_menu_open {
            self.completion.command_menu_open = false;
            self.completion.selected = 0;
            return true;
        }
        if !self.chat_has_commands() {
            // Proactively fetch full info in case commands haven't been loaded yet.
            self.request_chat_info(worker);
            if !self.chat_has_commands() {
                return false;
            }
        }
        if self.input_mode == InputMode::Off {
            self.input_mode = InputMode::Send;
        }
        self.composer_focus = true;
        self.completion.dismissed = false;
        self.completion.selected = 0;
        self.completion.command_menu_open = true;
        let _ = chat_id;
        true
    }

    fn popup_allowed(&self) -> bool {
        !self.completion.dismissed
            && self.composer_focus
            && matches!(
                self.input_mode,
                InputMode::Send | InputMode::Reply(_) | InputMode::Edit(_)
            )
            && !self.has_overlay()
            && !self.keyboard().is_some_and(|k| k.focused)
    }

    fn token(&self) -> Option<(usize, &str)> {
        if !self.popup_allowed() {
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

    fn active_inline_bot_prompt(&self) -> Option<(String, String)> {
        if !self.popup_allowed() || matches!(self.input_mode, InputMode::Edit(_)) {
            return None;
        }
        let (handle, query) = parse_inline_bot_prompt(&self.draft, self.draft_cursor)?;
        Some((handle.to_owned(), query.to_owned()))
    }

    fn resolve_known_inline_bot(&self, handle: &str) -> Option<Option<i64>> {
        let lower = handle.to_lowercase();
        if let Some(cached) = self.completion.cached_bot(&lower) {
            return Some(cached);
        }
        if let Some((id, is_bot)) = self.store.user_by_username(handle) {
            return Some(is_bot.then_some(id));
        }
        None
    }

    /// Schedules debounced remote queries (`searchChatMembers` / `getInlineQueryResults`)
    /// without any polling loop.
    pub fn observe_completion(&mut self, now: Instant) {
        let Some(chat_id) = self.store.active_chat else {
            self.clear_completion_chat();
            return;
        };

        // 1. Check inline bot prompt `@<handle> <query>`
        if let Some((handle, query)) = self.active_inline_bot_prompt() {
            self.completion.mention_deadline = None;
            let lower = handle.to_lowercase();
            match self.resolve_known_inline_bot(&handle) {
                Some(Some(bot_id)) => {
                    self.completion.resolve_deadline = None;
                    if self.completion.inline_chat != Some(chat_id)
                        || self.completion.inline_bot_id != bot_id
                        || self.completion.inline_query != query
                    {
                        self.completion.inline_chat = Some(chat_id);
                        self.completion.inline_bot_id = bot_id;
                        self.completion.inline_bot_username = handle;
                        self.completion.inline_query = query;
                        self.completion.inline_failed = false;
                        self.completion.inline_pending = None;
                        self.completion.inline_deadline = Some(now + INLINE_DEBOUNCE);
                        self.completion.selected = 0;
                    }
                }
                Some(None) => {
                    self.completion.clear_inline();
                }
                None => {
                    self.completion.inline_deadline = None;
                    let already_pending = self
                        .completion
                        .resolve_pending
                        .as_ref()
                        .is_some_and(|(h, _)| h == &lower);
                    let already_scheduled = self
                        .completion
                        .resolve_deadline
                        .as_ref()
                        .is_some_and(|(h, _)| h == &lower);
                    if !already_pending && !already_scheduled {
                        self.completion.inline_chat = Some(chat_id);
                        self.completion.inline_bot_username = handle;
                        self.completion.inline_query = query;
                        self.completion.resolve_deadline = Some((lower, now + INLINE_DEBOUNCE));
                    }
                }
            }
            return;
        } else if self.completion.inline_bot_id != 0
            || self.completion.inline_deadline.is_some()
            || self.completion.resolve_deadline.is_some()
            || !self.completion.inline_results.is_empty()
        {
            self.completion.clear_inline();
            self.store.clear_inline_thumbnails();
        }

        // 2. Check group/supergroup `@<prefix>` member search
        let is_group = self.store.chat(chat_id).is_some_and(|c| {
            matches!(
                c.peer,
                Some(ChatPeer::BasicGroup(_) | ChatPeer::Supergroup(_))
            )
        });
        if is_group
            && let Some((_, token)) = self.token()
            && let Some(prefix) = token.strip_prefix('@')
        {
            let query: String = prefix.chars().take(64).collect();
            if self.completion.mention_chat != Some(chat_id)
                || self.completion.mention_query != query
            {
                self.completion.mention_chat = Some(chat_id);
                self.completion.mention_query = query;
                self.completion.mention_deadline = Some(now + MENTION_DEBOUNCE);
            }
        } else {
            self.completion.mention_deadline = None;
        }
    }

    /// Fires due debounced completion network requests. Called from `CoreState::service`.
    pub fn service_completion(&mut self, worker: &TdWorker, now: Instant) -> bool {
        let mut changed = false;
        let Some(chat_id) = self.store.active_chat else {
            return false;
        };

        // Resolve unknown inline bot username via searchPublicChat
        if let Some((handle_lower, at)) = self.completion.resolve_deadline.clone()
            && at <= now
        {
            self.completion.resolve_deadline = None;
            let generation = self.next_sync_generation();
            let extra = format!("inline-bot-resolve:{generation}:{handle_lower}");
            let req = json!({
                "@type": "searchPublicChat",
                "username": handle_lower,
                "@extra": extra
            });
            if send_request(self, worker, req) {
                self.completion.resolve_pending = Some((handle_lower, extra));
                changed = true;
            }
        }

        // Fire debounced inline query
        if self.completion.inline_deadline.is_some_and(|at| at <= now) {
            self.completion.inline_deadline = None;
            if self.completion.inline_chat == Some(chat_id) && self.completion.inline_bot_id > 0 {
                let generation = self.next_sync_generation();
                let extra = format!("inline-query:{chat_id}:{generation}:0");
                let mut req = actions::get_inline_query_results(
                    self.completion.inline_bot_id,
                    chat_id,
                    &self.completion.inline_query,
                    "",
                );
                req["@extra"] = json!(extra);
                if send_request(self, worker, req) {
                    self.completion.inline_pending = Some((extra, false));
                    self.completion.inline_failed = false;
                    changed = true;
                }
            }
        }

        // Fire debounced group member search
        if self.completion.mention_deadline.is_some_and(|at| at <= now) {
            self.completion.mention_deadline = None;
            if self.completion.mention_chat == Some(chat_id) {
                let generation = self.next_sync_generation();
                let extra = format!("mention-members:{chat_id}:{generation}");
                let mut req = actions::search_chat_members(
                    chat_id,
                    &self.completion.mention_query,
                    MAX_MENTION_CANDIDATES,
                );
                req["@extra"] = json!(extra);
                if send_request(self, worker, req) {
                    self.completion.mention_pending = Some(extra);
                    changed = true;
                }
            }
        }

        // Hydrate up to 8 unknown user profiles returned by searchChatMembers
        let mut fetched = 0;
        while fetched < 8
            && let Some(uid) = self.completion.pending_member_users.pop_front()
        {
            if self.store.sender_name(Sender::User(uid)).is_some() {
                continue;
            }
            let req = json!({"@type": "getUser", "user_id": uid, "@extra": "sender-name"});
            if !send_request(self, worker, req) {
                self.completion.pending_member_users.push_front(uid);
                break;
            }
            fetched += 1;
        }
        changed
    }

    pub fn load_more_inline_results(&mut self, worker: &TdWorker) -> bool {
        let Some(chat_id) = self.store.active_chat else {
            return false;
        };
        if self.completion.inline_chat != Some(chat_id)
            || self.completion.inline_bot_id <= 0
            || self.completion.inline_pending.is_some()
            || self.completion.inline_next_offset.is_empty()
            || self.completion.inline_results.len() >= MAX_INLINE_RESULTS
        {
            return false;
        }
        let generation = self.next_sync_generation();
        let extra = format!("inline-query:{chat_id}:{generation}:1");
        let mut req = actions::get_inline_query_results(
            self.completion.inline_bot_id,
            chat_id,
            &self.completion.inline_query,
            &self.completion.inline_next_offset,
        );
        req["@extra"] = json!(extra);
        if send_request(self, worker, req) {
            self.completion.inline_pending = Some((extra, true));
            true
        } else {
            false
        }
    }

    /// Processes TDLib responses belonging to completion / inline bots / WebApps / contact sharing.
    pub fn receive_completion(&mut self, value: &Value) -> Option<(Option<Value>, bool)> {
        let extra = value["@extra"].as_str()?;
        let kind = value["@type"].as_str().unwrap_or_default();

        if extra.starts_with("mention-members:") {
            if self.completion.mention_pending.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.completion.mention_pending = None;
            if kind == "chatMembers" {
                let mut members = Vec::new();
                for m in value["members"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_MENTION_CANDIDATES)
                {
                    if m.pointer("/member_id/@type").and_then(Value::as_str)
                        != Some("messageSenderUser")
                    {
                        continue;
                    }
                    let Some(uid) = m.pointer("/member_id/user_id").and_then(Value::as_i64) else {
                        continue;
                    };
                    if uid <= 0 || members.iter().any(|x: &RemoteMember| x.user_id == uid) {
                        continue;
                    }
                    let is_bot = self.store.sender_is_bot(uid);
                    let role = member_role_from_status(&m["status"], is_bot);
                    members.push(RemoteMember { user_id: uid, role });
                    if self.store.sender_name(Sender::User(uid)).is_none()
                        && self.completion.pending_member_users.len() < 32
                        && !self.completion.pending_member_users.contains(&uid)
                    {
                        self.completion.pending_member_users.push_back(uid);
                    }
                }
                self.completion.remote_members = members;
                return Some((None, true));
            }
            return Some((None, false));
        }

        if extra.starts_with("inline-bot-resolve:") {
            let Some((handle_lower, _)) = self
                .completion
                .resolve_pending
                .take_if(|(_, tag)| tag == extra)
            else {
                return Some((None, false));
            };
            if kind == "chat"
                && value.pointer("/type/@type").and_then(Value::as_str) == Some("chatTypePrivate")
                && let Some(uid) = value.pointer("/type/user_id").and_then(Value::as_i64)
                && uid > 0
            {
                let generation = self.next_sync_generation();
                let next_extra = format!("inline-bot-user:{generation}:{handle_lower}");
                self.completion.resolve_pending = Some((handle_lower, next_extra.clone()));
                return Some((
                    Some(json!({"@type": "getUser", "user_id": uid, "@extra": next_extra})),
                    false,
                ));
            }
            self.completion.cache_bot(handle_lower, None);
            return Some((None, true));
        }

        if extra.starts_with("inline-bot-user:") {
            let Some((handle_lower, _)) = self
                .completion
                .resolve_pending
                .take_if(|(_, tag)| tag == extra)
            else {
                return Some((None, false));
            };
            if kind == "user"
                && let Some(uid) = value["id"].as_i64().filter(|id| *id > 0)
            {
                self.store.apply_user(value, uid, false);
                let is_bot =
                    value.pointer("/type/@type").and_then(Value::as_str) == Some("userTypeBot");
                let bot_id = is_bot.then_some(uid);
                self.completion.cache_bot(handle_lower, bot_id);
                if let Some(bot_id) = bot_id
                    && let Some(chat_id) = self.store.active_chat
                    && self.completion.inline_chat == Some(chat_id)
                {
                    self.completion.inline_bot_id = bot_id;
                    let generation = self.next_sync_generation();
                    let q_extra = format!("inline-query:{chat_id}:{generation}:0");
                    let mut req = actions::get_inline_query_results(
                        bot_id,
                        chat_id,
                        &self.completion.inline_query,
                        "",
                    );
                    req["@extra"] = json!(q_extra);
                    self.completion.inline_pending = Some((q_extra, false));
                    return Some((Some(req), true));
                }
            } else {
                self.completion.cache_bot(handle_lower, None);
            }
            return Some((None, true));
        }

        if extra.starts_with("inline-query:") {
            let Some((_, append)) = self
                .completion
                .inline_pending
                .take_if(|(tag, _)| tag == extra)
            else {
                return Some((None, false));
            };
            if kind == "inlineQueryResults" {
                self.completion.inline_query_id = integer(value.get("inline_query_id"));
                self.completion.inline_next_offset = bounded_str(value.get("next_offset"), 128);
                self.completion.inline_button = parse_inline_button(&value["button"]);
                self.completion.inline_failed = false;
                if !append {
                    self.completion.inline_results.clear();
                    self.completion.selected = 0;
                }
                let mut thumbs = Vec::new();
                for raw in value["results"].as_array().into_iter().flatten() {
                    if self.completion.inline_results.len() >= MAX_INLINE_RESULTS {
                        break;
                    }
                    if let Some((item, thumb)) = parse_inline_result(raw)
                        && !self
                            .completion
                            .inline_results
                            .iter()
                            .any(|existing| existing.id == item.id)
                    {
                        if let Some(f) = thumb {
                            thumbs.push(f);
                        }
                        self.completion.inline_results.push(item);
                    }
                }
                if !thumbs.is_empty() {
                    self.store.set_inline_thumbnails(thumbs);
                }
                let visual = self
                    .completion
                    .inline_results
                    .iter()
                    .filter(|r| r.kind.is_visual())
                    .count();
                self.completion.inline_layout = if !self.completion.inline_results.is_empty()
                    && visual * 2 >= self.completion.inline_results.len()
                {
                    InlineLayout::Grid
                } else {
                    InlineLayout::List
                };
                return Some((None, true));
            }
            self.completion.inline_failed = true;
            return Some((None, true));
        }

        if extra.starts_with("webapp:") {
            if self.completion.webapp_pending.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.completion.webapp_pending = None;
            if kind == "webAppOpenInfo"
                && let Some(url) = value["url"].as_str()
                && url.starts_with("https://")
                && crate::text::web_url(url)
            {
                let res = self.host.open_url(url);
                self.notice_error = res.is_err();
                self.notice = Some(res.map_or_else(|e| e, |()| "已打开网页应用".into()));
                return Some((None, true));
            }
            if kind == "httpUrl"
                && let Some(url) = value["url"].as_str()
                && url.starts_with("https://")
                && crate::text::web_url(url)
            {
                let res = self.host.open_url(url);
                self.notice_error = res.is_err();
                self.notice = Some(res.map_or_else(|e| e, |()| "已打开网页应用链接".into()));
                return Some((None, true));
            }
            self.sync_error(value, "无法打开网页应用");
            return Some((None, true));
        }

        if extra.starts_with("start-bot:") {
            let Some((_, _bot_id, parameter)) = self
                .completion
                .start_bot_pending
                .take_if(|(tag, _, _)| tag == extra)
            else {
                return Some((None, false));
            };
            if kind == "chat"
                && let Some(chat_id) = value["id"].as_i64().filter(|id| *id != 0)
            {
                self.store.merge_open_chat(chat_id, value, true);
                let cmd_text = if parameter.is_empty() {
                    "/start".into()
                } else {
                    format!("/start {parameter}")
                };
                self.notice = Some("已切换到机器人私聊".into());
                self.notice_error = false;
                return Some((
                    Some(actions::send_text(chat_id, cmd_text, None, None)),
                    true,
                ));
            }
            self.sync_error(value, "无法打开机器人会话");
            return Some((None, true));
        }

        if extra.starts_with("my-contact:") {
            let Some((_, chat_id)) = self
                .completion
                .phone_share_pending
                .take_if(|(tag, _)| tag == extra)
            else {
                return Some((None, false));
            };
            if kind == "user" {
                self.store.apply_me(value);
                let phone = self.store.me_phone_number.clone();
                if phone.is_empty() {
                    self.notice = Some("当前账号未获取到手机号".into());
                    self.notice_error = true;
                    return Some((None, true));
                }
                let req = actions::send_contact(
                    chat_id,
                    &phone,
                    &self.store.me_first_name,
                    &self.store.me_last_name,
                    self.store.me_user_id.unwrap_or_default(),
                );
                self.notice = Some("已发送我的手机号".into());
                self.notice_error = false;
                return Some((Some(req), true));
            }
            self.sync_error(value, "无法获取当前账号手机号");
            return Some((None, true));
        }

        None
    }

    pub fn composer_popup(&self) -> Option<ComposerPopup> {
        // 1. Explicit `[ / ]` command menu open
        if self.completion.command_menu_open {
            let query = self
                .draft
                .strip_prefix('/')
                .unwrap_or(self.draft.trim())
                .to_lowercase();
            let items = self.command_candidates(&query);
            if !items.is_empty() {
                return Some(ComposerPopup {
                    mode: PopupMode::Commands {
                        query,
                        from_menu: true,
                        items,
                    },
                });
            }
        }

        if !self.popup_allowed() {
            return None;
        }

        // 2. Inline Bot mode `@<bot> <query>`
        if let Some((handle, query)) = self.active_inline_bot_prompt() {
            let bot_id = match self.resolve_known_inline_bot(&handle) {
                Some(Some(id)) => id,
                Some(None) => 0,
                None => self.completion.inline_bot_id,
            };
            let loading = self.completion.inline_pending.is_some()
                || self.completion.inline_deadline.is_some()
                || self.completion.resolve_pending.is_some()
                || self.completion.resolve_deadline.is_some();
            if bot_id > 0 || loading {
                return Some(ComposerPopup {
                    mode: PopupMode::InlineBot(InlineBotSession {
                        bot_user_id: bot_id,
                        bot_username: handle,
                        query,
                        inline_query_id: self.completion.inline_query_id,
                        results: self.completion.inline_results.clone(),
                        next_offset: self.completion.inline_next_offset.clone(),
                        button: self.completion.inline_button.clone(),
                        layout: self.completion.inline_layout,
                        loading,
                        failed: self.completion.inline_failed,
                    }),
                });
            }
        }

        let (start, token) = self.token()?;
        let prefix = token.get(1..)?;
        let lower = prefix.to_lowercase();

        match token.as_bytes()[0] {
            b'@' => {
                let items = self.mention_candidates(&lower);
                let loading = self.completion.mention_pending.is_some()
                    || self.completion.mention_deadline.is_some();
                if items.is_empty() && !loading {
                    return None;
                }
                Some(ComposerPopup {
                    mode: PopupMode::Mentions {
                        query: lower,
                        loading,
                        items,
                    },
                })
            }
            b'/' if start == 0 => {
                // Never show hardcoded fake commands in non-bot chats!
                let items = self.command_candidates(&lower);
                if items.is_empty() {
                    None
                } else {
                    Some(ComposerPopup {
                        mode: PopupMode::Commands {
                            query: lower,
                            from_menu: false,
                            items,
                        },
                    })
                }
            }
            b':' if lower.len() >= 2 => {
                let items: Vec<EmojiCandidate> = EMOJI
                    .split_whitespace()
                    .filter(|s| s.starts_with(&lower))
                    .take(MAX_EMOJI_CANDIDATES)
                    .filter_map(|s| {
                        let (name, symbol) = s.split_at(s.find(|c: char| !c.is_ascii())?);
                        Some(EmojiCandidate {
                            emoji: symbol.to_owned(),
                            shortcode: format!(":{name}:"),
                        })
                    })
                    .collect();
                (!items.is_empty()).then_some(ComposerPopup {
                    mode: PopupMode::Emoji {
                        query: lower,
                        items,
                    },
                })
            }
            _ => None,
        }
    }

    fn mention_candidates(&self, needle: &str) -> Vec<MentionCandidate> {
        let now = unix_now();
        let active_chat = self.store.active_chat;
        let mut out: Vec<MentionCandidate> = Vec::new();
        let mut push_user = |uid: i64, role_override: Option<MemberRole>| {
            if uid <= 0
                || out.len() >= MAX_MENTION_CANDIDATES
                || out.iter().any(|m| m.user_id == uid)
            {
                return;
            }
            let sender = Sender::User(uid);
            let username = self.store.sender_username(uid).to_owned();
            let name = self
                .store
                .sender_name(sender)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if !username.is_empty() {
                        username.clone()
                    } else {
                        format!("用户 {uid}")
                    }
                });
            let matches = needle.is_empty()
                || username.to_lowercase().contains(needle)
                || name.to_lowercase().contains(needle);
            if !matches {
                return;
            }
            let is_bot = self.store.sender_is_bot(uid);
            let role = match role_override {
                Some(MemberRole::Creator) => MemberRole::Creator,
                Some(MemberRole::Administrator) => MemberRole::Administrator,
                _ if is_bot => MemberRole::Bot,
                Some(r) => r,
                None => MemberRole::Member,
            };
            let avatar_file_id = self.store.sender_avatar(sender).map(|a| a.file_id);
            let online = self.store.user_status(uid).is_online(now);
            out.push(MentionCandidate {
                user_id: uid,
                name,
                username,
                avatar_file_id,
                role,
                online,
            });
        };

        // 1. Remote searchChatMembers results for the active chat first
        if self.completion.mention_chat == active_chat {
            for member in &self.completion.remote_members {
                push_user(member.user_id, Some(member.role));
            }
        }
        // 2. Merge local known users (including users without @username)
        for uid in self.store.local_mention_users() {
            push_user(uid, None);
        }

        // Prioritize prefix matches over substring matches
        if !needle.is_empty() {
            out.sort_by_key(|c| {
                let u_lower = c.username.to_lowercase();
                let n_lower = c.name.to_lowercase();
                if u_lower.starts_with(needle) {
                    0u8
                } else if n_lower.starts_with(needle) {
                    1
                } else {
                    2
                }
            });
        }
        out
    }

    fn command_candidates(&self, needle: &str) -> Vec<CommandCandidate> {
        let Some(chat) = self.store.active_chat.and_then(|id| self.store.chat(id)) else {
            return vec![];
        };
        if chat.bot_commands.is_empty() {
            return vec![];
        }
        let multi_bot = chat.has_multiple_bots();
        let is_group = matches!(
            chat.peer,
            Some(ChatPeer::BasicGroup(_) | ChatPeer::Supergroup(_))
        );
        let mut items: Vec<(u8, CommandCandidate)> = Vec::new();
        for cmd in &chat.bot_commands {
            let c_lower = cmd.command.to_lowercase();
            let d_lower = cmd.description.to_lowercase();
            let rank = if needle.is_empty() || c_lower.starts_with(needle) {
                0u8
            } else if c_lower.contains(needle) {
                1
            } else if d_lower.contains(needle) {
                2
            } else {
                continue;
            };
            let bot_username = if cmd.bot_user_id > 0 {
                self.store.sender_username(cmd.bot_user_id).to_owned()
            } else {
                String::new()
            };
            let insert = if is_group && multi_bot && !bot_username.is_empty() {
                format!("/{}@{bot_username}", cmd.command)
            } else {
                format!("/{}", cmd.command)
            };
            let bot_avatar_file_id = (cmd.bot_user_id > 0)
                .then(|| self.store.sender_avatar(Sender::User(cmd.bot_user_id)))
                .flatten()
                .map(|a| a.file_id);
            items.push((
                rank,
                CommandCandidate {
                    command: cmd.command.clone(),
                    insert,
                    description: cmd.description.clone(),
                    bot_user_id: cmd.bot_user_id,
                    bot_username,
                    bot_avatar_file_id,
                },
            ));
            if items.len() >= MAX_COMMAND_CANDIDATES {
                break;
            }
        }
        items.sort_by_key(|(rank, _)| *rank);
        items.into_iter().map(|(_, c)| c).collect()
    }

    /// Backwards-compatible flat projection for simple callers & tests.
    pub fn suggestions(&self) -> Vec<(String, String)> {
        let Some(popup) = self.composer_popup() else {
            return vec![];
        };
        match popup.mode {
            PopupMode::Mentions { items, .. } => items
                .into_iter()
                .map(|m| {
                    let primary = if !m.username.is_empty() {
                        format!("@{}", m.username)
                    } else {
                        m.name.clone()
                    };
                    let secondary = if !m.username.is_empty() {
                        m.name
                    } else {
                        "无用户名提及".into()
                    };
                    (primary, secondary)
                })
                .collect(),
            PopupMode::InlineBot(s) => s
                .results
                .into_iter()
                .map(|r| (r.title, r.description))
                .collect(),
            PopupMode::Commands { items, .. } => items
                .into_iter()
                .map(|c| (c.insert, c.description))
                .collect(),
            PopupMode::Emoji { items, .. } => {
                items.into_iter().map(|e| (e.emoji, e.shortcode)).collect()
            }
        }
    }

    pub fn accept_completion(&mut self, i: usize) {
        let Some(popup) = self.composer_popup() else {
            return;
        };
        match popup.mode {
            PopupMode::Mentions { items, .. } => {
                let Some((start, _)) = self.token() else {
                    return;
                };
                let Some(item) = items.into_iter().nth(i) else {
                    return;
                };
                let mut insert = item.insert_token();
                let end = text::cursor(&self.draft, self.draft_cursor);
                if !self.draft[end..].starts_with(char::is_whitespace) {
                    insert.push(' ');
                }
                self.draft.replace_range(start..end, &insert);
                self.draft_cursor = start + insert.len();
                self.completion.reset_interaction();
            }
            PopupMode::Commands {
                items, from_menu, ..
            } => {
                let Some(item) = items.into_iter().nth(i) else {
                    return;
                };
                let mut insert = item.insert;
                if from_menu && !self.draft.starts_with('/') {
                    insert.push(' ');
                    self.draft = insert;
                    self.draft_cursor = self.draft.len();
                } else {
                    let (start, end) = self
                        .token()
                        .map(|(s, _)| (s, text::cursor(&self.draft, self.draft_cursor)))
                        .unwrap_or((0, self.draft.len()));
                    if !self.draft[end..].starts_with(char::is_whitespace) {
                        insert.push(' ');
                    }
                    self.draft.replace_range(start..end, &insert);
                    self.draft_cursor = start + insert.len();
                }
                self.completion.reset_interaction();
            }
            PopupMode::Emoji { items, .. } => {
                let Some((start, _)) = self.token() else {
                    return;
                };
                let Some(item) = items.into_iter().nth(i) else {
                    return;
                };
                let end = text::cursor(&self.draft, self.draft_cursor);
                self.draft.replace_range(start..end, &item.emoji);
                self.draft_cursor = start + item.emoji.len();
                self.completion.reset_interaction();
            }
            PopupMode::InlineBot(_) => {
                // Inline results need a worker to call sendInlineQueryResultMessage.
                // Use accept_completion_with_worker or send_inline_result.
            }
        }
    }

    pub fn accept_completion_with_worker(&mut self, worker: &TdWorker, i: usize) -> bool {
        let Some(popup) = self.composer_popup() else {
            return false;
        };
        if matches!(popup.mode, PopupMode::InlineBot(_)) {
            return self.send_inline_result(worker, i);
        }
        self.accept_completion(i);
        true
    }

    pub fn send_inline_result(&mut self, worker: &TdWorker, i: usize) -> bool {
        let Some(chat_id) = self.store.active_chat else {
            return false;
        };
        let Some(item) = self.completion.inline_results.get(i).cloned() else {
            return false;
        };
        if self.completion.inline_query_id == 0 {
            return false;
        }
        let reply_to = match self.input_mode {
            InputMode::Reply(id) => Some(id),
            _ => None,
        };
        let mut req = actions::send_inline_query_result_message(
            chat_id,
            self.completion.inline_query_id,
            &item.id,
            reply_to,
        );
        self.scope_outgoing_request(&mut req);
        if self.silent_send {
            req["options"] = json!({"@type":"messageSendOptions","disable_notification":true});
        }
        if send_request(self, worker, req) {
            self.draft.clear();
            self.draft_cursor = 0;
            self.reply_quote = None;
            if matches!(self.input_mode, InputMode::Reply(_)) {
                self.input_mode = InputMode::Send;
            }
            self.completion.clear_inline();
            self.completion.reset_interaction();
            self.store.clear_inline_thumbnails();
            true
        } else {
            false
        }
    }

    pub fn trigger_inline_bot_button(&mut self, worker: &TdWorker) -> bool {
        let Some(button) = self.completion.inline_button.clone() else {
            return false;
        };
        let bot_id = self.completion.inline_bot_id;
        match button.action {
            InlineButtonAction::StartBot { parameter } => {
                if bot_id <= 0 {
                    return false;
                }
                let generation = self.next_sync_generation();
                let extra = format!("start-bot:{bot_id}:{generation}");
                let req = json!({
                    "@type": "createPrivateChat",
                    "user_id": bot_id,
                    "force": true,
                    "@extra": extra
                });
                if send_request(self, worker, req) {
                    self.completion.start_bot_pending = Some((extra, bot_id, parameter));
                    self.completion.clear_inline();
                    self.store.clear_inline_thumbnails();
                    true
                } else {
                    false
                }
            }
            InlineButtonAction::WebApp { url } => self.open_web_app(worker, bot_id, &url),
        }
    }

    pub fn execute_bot_command(&mut self, worker: &TdWorker, i: usize, send_now: bool) -> bool {
        let Some(popup) = self.composer_popup() else {
            return false;
        };
        let PopupMode::Commands { items, .. } = popup.mode else {
            return false;
        };
        let Some(item) = items.into_iter().nth(i) else {
            return false;
        };
        if !send_now {
            self.accept_completion(i);
            return true;
        }
        let Some(chat_id) = self.store.active_chat else {
            return false;
        };
        let reply_to = match self.input_mode {
            InputMode::Reply(id) => Some(id),
            _ => None,
        };
        let req = actions::send_text(chat_id, item.insert, reply_to, None);
        if send_request(self, worker, req) {
            self.draft.clear();
            self.draft_cursor = 0;
            self.completion.reset_interaction();
            true
        } else {
            false
        }
    }

    pub fn open_web_app(&mut self, worker: &TdWorker, bot_user_id: i64, url: &str) -> bool {
        if !url.starts_with("https://") || !text::web_url(url) {
            self.notice = Some("仅允许有效的 HTTPS 网页应用地址".into());
            self.notice_error = true;
            return true;
        }
        if let Some(chat_id) = self.store.active_chat
            && bot_user_id > 0
            && !self.demo
        {
            let generation = self.next_sync_generation();
            let extra = format!("webapp:{chat_id}:{generation}");
            let mut req = actions::open_web_app(chat_id, bot_user_id, url);
            req["@extra"] = json!(extra);
            if send_request(self, worker, req) {
                self.completion.webapp_pending = Some(extra);
                self.notice = Some("正在启动网页应用…".into());
                self.notice_error = false;
                return true;
            }
        }
        let res = self.host.open_url(url);
        self.notice_error = res.is_err();
        self.notice = Some(res.map_or_else(|e| e, |()| "已打开网页应用".into()));
        true
    }

    pub fn share_own_phone_number(&mut self, worker: &TdWorker, chat_id: i64) -> bool {
        if !self.store.me_phone_number.is_empty() {
            let req = actions::send_contact(
                chat_id,
                &self.store.me_phone_number,
                &self.store.me_first_name,
                &self.store.me_last_name,
                self.store.me_user_id.unwrap_or_default(),
            );
            if send_request(self, worker, req) {
                self.notice = Some("已发送我的手机号".into());
                self.notice_error = false;
                return true;
            }
            return false;
        }
        let generation = self.next_sync_generation();
        let extra = format!("my-contact:{chat_id}:{generation}");
        if send_request(self, worker, json!({"@type": "getMe", "@extra": extra})) {
            self.completion.phone_share_pending = Some((extra, chat_id));
            self.notice = Some("正在获取手机号并发送…".into());
            self.notice_error = false;
            true
        } else {
            false
        }
    }

    pub fn completion_key(&mut self, code: EditKey) -> bool {
        if !matches!(
            code,
            EditKey::Up | EditKey::Down | EditKey::Enter | EditKey::Tab | EditKey::Esc
        ) {
            self.completion.dismissed = false;
            self.completion.selected = 0;
            return false;
        }
        let Some(popup) = self.composer_popup() else {
            return false;
        };
        let n = popup.len();
        if n == 0 {
            if code == EditKey::Esc {
                self.completion.dismissed = true;
                self.completion.command_menu_open = false;
                return true;
            }
            return false;
        }
        let i = self.completion.selected.min(n - 1);
        match code {
            EditKey::Up => self.completion.selected = (i + n - 1) % n,
            EditKey::Down => self.completion.selected = (i + 1) % n,
            EditKey::Esc => {
                self.completion.dismissed = true;
                self.completion.command_menu_open = false;
            }
            _ => self.accept_completion(i),
        }
        true
    }

    pub fn completion_key_with_worker(&mut self, worker: &TdWorker, code: EditKey) -> bool {
        if !matches!(
            code,
            EditKey::Up | EditKey::Down | EditKey::Enter | EditKey::Tab | EditKey::Esc
        ) {
            self.completion.dismissed = false;
            self.completion.selected = 0;
            return false;
        }
        let Some(popup) = self.composer_popup() else {
            return false;
        };
        let n = popup.len();
        if n == 0 {
            if code == EditKey::Esc {
                self.completion.dismissed = true;
                self.completion.command_menu_open = false;
                return true;
            }
            return false;
        }
        let i = self.completion.selected.min(n - 1);
        match code {
            EditKey::Up => self.completion.selected = (i + n - 1) % n,
            EditKey::Down => self.completion.selected = (i + 1) % n,
            EditKey::Esc => {
                self.completion.dismissed = true;
                self.completion.command_menu_open = false;
            }
            EditKey::Enter | EditKey::Tab => {
                self.accept_completion_with_worker(worker, i);
            }
            _ => {}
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
        let Some(button) = self
            .keyboard()
            .filter(|k| !k.hidden)
            .and_then(|k| k.rows.iter().flatten().nth(i))
            .cloned()
        else {
            return;
        };
        match button.kind {
            ReplyButtonKind::Text => {
                let mut req = actions::send_text(chat, String::new(), None, None);
                req["input_message_content"]["text"] =
                    json!({"@type":"formattedText","text":button.text,"entities":[]});
                req["input_message_content"]["clear_draft"] = json!(false);
                if send_request(self, worker, req)
                    && let Some(k) = self.keyboard_mut()
                {
                    k.hidden = k.one_time;
                    k.focused = false;
                }
            }
            ReplyButtonKind::RequestPhoneNumber => {
                if let Some(k) = self.keyboard_mut() {
                    k.focused = false;
                }
                self.prompt(
                    crate::operations::Dialog::SharePhoneNumber,
                    format!("确认向当前会话分享您的手机号？（{}）", button.text),
                );
            }
            ReplyButtonKind::RequestPoll {
                force_regular,
                force_quiz,
            } => {
                if let Some(k) = self.keyboard_mut() {
                    k.focused = false;
                }
                self.open_poll_creator(force_regular, force_quiz);
            }
            ReplyButtonKind::WebApp(url) => {
                if let Some(k) = self.keyboard_mut() {
                    k.focused = false;
                }
                let bot_user_id = self
                    .store
                    .chat(chat)
                    .and_then(|c| match c.peer {
                        Some(ChatPeer::Private(uid)) => Some(uid),
                        _ => None,
                    })
                    .unwrap_or(0);
                self.open_web_app(worker, bot_user_id, &url);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Action, Command,
        auth::AuthFlow,
        host::TestHost,
        tdlib::{TdCommand, TdEvent},
    };
    use std::sync::Arc;

    fn make_state() -> (CoreState, TdWorker, std::sync::mpsc::Receiver<TdCommand>) {
        let mut s = CoreState::new(AuthFlow::empty(), Arc::new(TestHost::default()));
        s.auth.state = "authorizationStateReady".into();
        s.tdlib_connected = true;
        s.store.apply(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 10,
                "title": "开发群",
                "type": {"@type": "chatTypeSupergroup", "supergroup_id": 100, "is_channel": false},
                "positions": [{"list": {"@type": "chatListMain"}, "order": 100}]
            }
        }));
        s.store.open(10);
        s.selected_chat = Some(10);
        s.input_mode = InputMode::Send;
        s.composer_focus = true;
        let (worker, rx) = TdWorker::test_pair();
        (s, worker, rx)
    }

    fn drain_requests(rx: &std::sync::mpsc::Receiver<TdCommand>) -> Vec<Value> {
        rx.try_iter()
            .filter_map(|c| match c {
                TdCommand::Request(v) => Some(v),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn non_bot_chat_never_shows_hardcoded_fake_commands() {
        let (mut s, _worker, _rx) = make_state();
        s.draft = "/".into();
        s.draft_cursor = 1;
        assert!(s.composer_popup().is_none());
        assert!(s.suggestions().is_empty());
        assert!(!s.chat_has_commands());
    }

    #[test]
    fn multi_bot_group_commands_format_with_username_and_filter_by_description() {
        let (mut s, worker, rx) = make_state();
        s.store.apply_user(
            &json!({"first_name":"Alpha","username":"alpha_bot","type":{"@type":"userTypeBot"}}),
            201,
            false,
        );
        s.store.apply_user(
            &json!({"first_name":"Beta","username":"beta_bot","type":{"@type":"userTypeBot"}}),
            202,
            false,
        );
        s.store.apply(&json!({
            "@type": "updateSupergroupFullInfo",
            "supergroup_id": 100,
            "supergroup_full_info": {
                "bot_commands": [
                    {"bot_user_id": 201, "commands": [
                        {"command": "status", "description": "查看服务健康状态"},
                        {"command": "deploy", "description": "触发构建部署"}
                    ]},
                    {"bot_user_id": 202, "commands": [
                        {"command": "weather", "description": "查询实时天气预报"}
                    ]}
                ]
            }
        }));
        assert!(s.chat_has_commands());
        // Filter by Chinese description!
        s.draft = "/天气".into();
        s.draft_cursor = s.draft.len();
        let popup = s.composer_popup().expect("command popup");
        let PopupMode::Commands { items, .. } = popup.mode else {
            panic!("expected commands popup");
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].insert, "/weather@beta_bot");
        assert_eq!(items[0].bot_username, "beta_bot");

        // Toggle command menu and send immediately
        s.draft.clear();
        s.draft_cursor = 0;
        assert!(s.toggle_command_menu(&worker));
        assert!(s.execute_bot_command(&worker, 0, true));
        let sent = drain_requests(&rx);
        assert_eq!(sent.last().unwrap()["@type"], "sendMessage");
        assert_eq!(
            sent.last().unwrap()["input_message_content"]["text"]["text"],
            "/status@alpha_bot"
        );
    }

    #[test]
    fn mentions_support_remote_search_roles_and_users_without_username() {
        let (mut s, worker, rx) = make_state();
        let t0 = Instant::now();
        // Local user without username
        s.store.apply_user(
            &json!({"first_name":"林小叶","last_name":"","type":{"@type":"userTypeRegular"}}),
            301,
            false,
        );
        s.store.apply_user(
            &json!({"first_name":"管理员","username":"mod_user","type":{"@type":"userTypeRegular"}}),
            302,
            false,
        );
        s.dispatch(&worker, Command::SetDraft("你好 @".into()), t0);
        let due = s.next_sync_deadline(false).expect("mention debounce");
        assert!(due > t0);
        s.service(&worker, due, true);
        let req = drain_requests(&rx)
            .into_iter()
            .find(|r| r["@type"] == "searchChatMembers")
            .expect("searchChatMembers request");
        assert_eq!(req["chat_id"], 10);
        s.apply(TdEvent::Update(json!({
            "@type": "chatMembers",
            "@extra": req["@extra"],
            "members": [
                {"member_id": {"@type": "messageSenderUser", "user_id": 302}, "status": {"@type": "chatMemberStatusAdministrator"}},
                {"member_id": {"@type": "messageSenderUser", "user_id": 301}, "status": {"@type": "chatMemberStatusMember"}}
            ]
        })));
        let popup = s.composer_popup().expect("mentions popup");
        let PopupMode::Mentions { items, .. } = popup.mode else {
            panic!("expected mentions");
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].role, MemberRole::Administrator);
        assert_eq!(items[1].user_id, 301);
        assert!(items[1].username.is_empty());

        // Accept user without username -> generates tg://user?id= markdown link
        s.accept_completion(1);
        assert_eq!(s.draft, "你好 [林小叶](tg://user?id=301) ");
        let formatted = crate::markdown::formatted_text(&s.draft);
        assert_eq!(
            formatted["entities"][0]["type"]["@type"],
            "textEntityTypeMentionName"
        );
        assert_eq!(formatted["entities"][0]["type"]["user_id"], 301);
    }

    #[test]
    fn inline_bot_debounces_paginates_switches_layout_and_sends_result() {
        let (mut s, worker, rx) = make_state();
        let t0 = Instant::now();
        s.store.apply_user(
            &json!({"first_name":"GifBot","username":"gif","type":{"@type":"userTypeBot"}}),
            401,
            false,
        );
        s.dispatch(&worker, Command::SetDraft("@gif cat".into()), t0);
        let due = s.next_sync_deadline(false).expect("inline debounce");
        assert!(due >= t0 + Duration::from_millis(250));
        s.service(&worker, due, true);
        let req = drain_requests(&rx)
            .into_iter()
            .find(|r| r["@type"] == "getInlineQueryResults")
            .expect("getInlineQueryResults");
        assert_eq!(req["bot_user_id"], 401);
        assert_eq!(req["query"], "cat");

        s.apply(TdEvent::Update(json!({
            "@type": "inlineQueryResults",
            "@extra": req["@extra"],
            "inline_query_id": "998877",
            "next_offset": "page-2",
            "button": {
                "text": "配置机器人",
                "type": {"@type": "inlineQueryResultsButtonTypeStartBot", "parameter": "setup"}
            },
            "results": [
                {"@type": "inlineQueryResultAnimation", "id": "r1", "title": "Cat 1"},
                {"@type": "inlineQueryResultPhoto", "id": "r2", "title": "Cat 2"}
            ]
        })));

        let popup = s.composer_popup().expect("inline popup");
        let PopupMode::InlineBot(session) = popup.mode else {
            panic!("expected inline bot popup");
        };
        assert_eq!(session.layout, InlineLayout::Grid);
        assert_eq!(session.results.len(), 2);
        assert_eq!(session.next_offset, "page-2");
        assert!(session.button.is_some());

        // Pagination
        assert!(s.load_more_inline_results(&worker));
        let page2 = drain_requests(&rx)
            .into_iter()
            .find(|r| r["@type"] == "getInlineQueryResults")
            .expect("page 2 request");
        assert_eq!(page2["offset"], "page-2");
        s.apply(TdEvent::Update(json!({
            "@type": "inlineQueryResults",
            "@extra": page2["@extra"],
            "inline_query_id": "998877",
            "next_offset": "",
            "results": [
                {"@type": "inlineQueryResultAnimation", "id": "r3", "title": "Cat 3"}
            ]
        })));
        assert_eq!(s.completion.inline_results.len(), 3);

        // Send selected result
        assert!(s.send_inline_result(&worker, 1));
        let sent = drain_requests(&rx)
            .into_iter()
            .find(|r| r["@type"] == "sendInlineQueryResultMessage")
            .expect("sendInlineQueryResultMessage");
        assert_eq!(sent["query_id"], "998877");
        assert_eq!(sent["result_id"], "r2");
        assert_eq!(sent["hide_via_bot"], false);
        assert!(s.draft.is_empty());
    }

    #[test]
    fn special_reply_keyboard_buttons_and_webapp_launch_work() {
        let (mut s, worker, rx) = make_state();
        s.store.chat_mut_by_id(10).unwrap().peer = Some(ChatPeer::Private(501));
        s.store.chat_mut_by_id(10).unwrap().apply_markup(
            99,
            &json!({
                "@type": "replyMarkupShowKeyboard",
                "rows": [[
                    {"text": "分享手机", "type": {"@type": "keyboardButtonTypeRequestPhoneNumber"}},
                    {"text": "创建测验", "type": {"@type": "keyboardButtonTypeRequestPoll", "force_quiz": true}},
                    {"text": "打开小程序", "type": {"@type": "keyboardButtonTypeWebApp", "url": "https://app.example.com"}}
                ]]
            }),
        );

        // 1. RequestPhoneNumber -> confirmation dialog -> getMe -> inputMessageContact
        s.send_button(&worker, 0);
        assert!(matches!(
            s.choice.as_ref().map(|c| &c.kind),
            Some(crate::operations::Dialog::SharePhoneNumber)
        ));
        s.dispatch(
            &worker,
            Command::PerformAction(Action::Choose(0)),
            Instant::now(),
        );
        let get_me = drain_requests(&rx)
            .into_iter()
            .find(|r| r["@type"] == "getMe")
            .expect("getMe");
        let (follow, _) = s.apply(TdEvent::Update(json!({
            "@type": "user",
            "@extra": get_me["@extra"],
            "id": 777,
            "first_name": "Alice",
            "last_name": "",
            "phone_number": "+15551234567"
        })));
        let contact = follow.expect("contact sendMessage");
        assert_eq!(
            contact["input_message_content"]["@type"],
            "inputMessageContact"
        );
        assert_eq!(
            contact["input_message_content"]["contact"]["phone_number"],
            "+15551234567"
        );

        // 2. RequestPoll -> opens PollCreator with force_quiz
        s.send_button(&worker, 1);
        assert!(
            s.poll_creator
                .as_ref()
                .is_some_and(|p| p.is_quiz && p.force_quiz)
        );
        s.dispatch(
            &worker,
            Command::UpdatePollCreator {
                question: "1+1=?".into(),
                options: vec!["2".into(), "3".into()],
                is_anonymous: true,
                allows_multiple_answers: false,
                is_quiz: true,
                correct_option: 0,
                explanation: "基础算术".into(),
            },
            Instant::now(),
        );
        s.dispatch(&worker, Command::SubmitPollCreator, Instant::now());
        let poll_req = drain_requests(&rx)
            .into_iter()
            .find(|r| r["input_message_content"]["@type"] == "inputMessagePoll")
            .expect("inputMessagePoll");
        assert_eq!(
            poll_req["input_message_content"]["type"]["@type"],
            "pollTypeQuiz"
        );

        // 3. WebApp -> calls TDLib openWebApp -> receives webAppOpenInfo
        s.send_button(&worker, 2);
        let webapp_req = drain_requests(&rx)
            .into_iter()
            .find(|r| r["@type"] == "openWebApp")
            .expect("openWebApp");
        assert_eq!(webapp_req["bot_user_id"], 501);
        s.apply(TdEvent::Update(json!({
            "@type": "webAppOpenInfo",
            "@extra": webapp_req["@extra"],
            "url": "https://app.example.com/#tgWebAppData=signed"
        })));
        assert_eq!(s.notice.as_deref(), Some("已打开网页应用"));
    }
}
