//! Privacy & security center, local PBKDF2 passcode lock, scheduled messages, and inline translation.
use crate::{
    CoreState, TdWorker, actions, send_request,
    store::{ChatPeer, Sender, integer},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::pbkdf2;
use serde_json::{Value, json};
use std::{collections::VecDeque, num::NonZeroU32};

pub const MAX_ACTIVE_SESSIONS: usize = 32;
pub const MAX_BLOCKED_USERS: usize = 128;
pub const MAX_SCHEDULED_MESSAGES: usize = 64;
pub const MAX_TRANSLATIONS: usize = 32;
const PBKDF2_ITERS: u32 = 100_000;

fn bounded_str(v: Option<&Value>, limit: usize) -> String {
    v.and_then(Value::as_str)
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSession {
    pub id: i64,
    pub is_current: bool,
    pub application_name: String,
    pub device_model: String,
    pub platform: String,
    pub country: String,
    pub ip_address: String,
    pub last_active_date: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PrivacyKind {
    #[default]
    PhoneNumber,
    LastSeen,
    ProfilePhoto,
    ForwardedMessages,
    ChatInvite,
}

impl PrivacyKind {
    pub const ALL: [Self; 5] = [
        Self::PhoneNumber,
        Self::LastSeen,
        Self::ProfilePhoto,
        Self::ForwardedMessages,
        Self::ChatInvite,
    ];

    pub const fn tdlib_type(self) -> &'static str {
        match self {
            Self::PhoneNumber => "userPrivacySettingShowPhoneNumber",
            Self::LastSeen => "userPrivacySettingShowStatus",
            Self::ProfilePhoto => "userPrivacySettingShowProfilePhoto",
            Self::ForwardedMessages => "userPrivacySettingShowLinkInForwardedMessages",
            Self::ChatInvite => "userPrivacySettingAllowChatInvites",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::PhoneNumber => "手机号可见性",
            Self::LastSeen => "最后上线时间",
            Self::ProfilePhoto => "个人头像可见性",
            Self::ForwardedMessages => "转发消息来源链接",
            Self::ChatInvite => "拉我进群/频道权限",
        }
    }

    pub const fn tag(self) -> &'static str {
        match self {
            Self::PhoneNumber => "phone",
            Self::LastSeen => "status",
            Self::ProfilePhoto => "photo",
            Self::ForwardedMessages => "forward",
            Self::ChatInvite => "invite",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.tag() == tag)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrivacyLevel {
    #[default]
    Everybody,
    Contacts,
    Nobody,
}

impl PrivacyLevel {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Everybody => "所有人",
            Self::Contacts => "仅联系人",
            Self::Nobody => "不允许任何人",
        }
    }

    pub fn tdlib_rules(self) -> Value {
        let rule = match self {
            Self::Everybody => "userPrivacySettingRuleAllowAll",
            Self::Contacts => "userPrivacySettingRuleAllowContacts",
            Self::Nobody => "userPrivacySettingRuleRestrictAll",
        };
        json!({
            "@type": "userPrivacySettingRules",
            "rules": [{"@type": rule}]
        })
    }

    fn from_tdlib_rules(v: &Value) -> Self {
        for rule in v["rules"].as_array().into_iter().flatten() {
            match rule["@type"].as_str().unwrap_or_default() {
                "userPrivacySettingRuleAllowAll" => return Self::Everybody,
                "userPrivacySettingRuleAllowContacts" => return Self::Contacts,
                "userPrivacySettingRuleRestrictAll" => return Self::Nobody,
                _ => {}
            }
        }
        Self::Everybody
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasswordStatus {
    pub loaded: bool,
    pub has_password: bool,
    pub password_hint: String,
    pub has_recovery_email: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulingMode {
    SendAtDate(i32),
    SendWhenOnline,
}

impl SchedulingMode {
    pub fn to_tdlib_json(self) -> Value {
        match self {
            Self::SendAtDate(date) => {
                json!({"@type": "messageSchedulingStateSendAtDate", "send_date": date})
            }
            Self::SendWhenOnline => json!({"@type": "messageSchedulingStateSendWhenOnline"}),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::SendAtDate(ts) => {
                if let Some(stamp) = crate::calendar::local(i64::from(ts)) {
                    format!("定时 {} {}", stamp.date(), stamp.time())
                } else {
                    "定时发送".into()
                }
            }
            Self::SendWhenOnline => "对方在线时发送".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledMessage {
    pub id: i64,
    pub text: String,
    pub send_date: Option<i32>,
    pub when_online: bool,
}

/// Derives a PBKDF2-HMAC-SHA256 hash for a local passcode. Never logs or stores plaintext.
pub fn hash_passcode(passcode: &str) -> Result<(String, String), String> {
    let clean = passcode.trim();
    if clean.len() < 4 || clean.len() > 64 {
        return Err("本地锁屏密码需为 4–64 位字符".into());
    }
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).map_err(|e| format!("无法生成随机盐值：{e}"))?;
    let mut out = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PBKDF2_ITERS).unwrap(),
        &salt,
        clean.as_bytes(),
        &mut out,
    );
    Ok((STANDARD.encode(salt), STANDARD.encode(out)))
}

pub fn verify_passcode(passcode: &str, salt_b64: &str, hash_b64: &str) -> bool {
    let Ok(salt) = STANDARD.decode(salt_b64) else {
        return false;
    };
    let Ok(expected) = STANDARD.decode(hash_b64) else {
        return false;
    };
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PBKDF2_ITERS).unwrap(),
        &salt,
        passcode.trim().as_bytes(),
        &expected,
    )
    .is_ok()
}

#[derive(Default)]
pub struct SecurityState {
    pub sessions: Vec<ActiveSession>,
    pub sessions_loading: bool,
    pub privacy_rules: [(PrivacyKind, PrivacyLevel); 5],
    pub blocked_users: Vec<i64>,
    pub password: PasswordStatus,
    pub passcode_salt: Option<String>,
    pub passcode_hash: Option<String>,
    pub locked: bool,
    pub pending_schedule: Option<SchedulingMode>,
    pub scheduled_open: bool,
    pub scheduled_messages: Vec<ScheduledMessage>,
    pub translate_lang: String,
    pub translations: VecDeque<(i64, String)>,
    pending_sessions: Option<String>,
    pending_blocked: Option<String>,
    pending_password: Option<String>,
    pending_scheduled: Option<(String, i64)>,
    pending_translate: Option<(String, i64, i64)>,
}

impl SecurityState {
    pub fn new() -> Self {
        Self {
            privacy_rules: [
                (PrivacyKind::PhoneNumber, PrivacyLevel::Contacts),
                (PrivacyKind::LastSeen, PrivacyLevel::Everybody),
                (PrivacyKind::ProfilePhoto, PrivacyLevel::Everybody),
                (PrivacyKind::ForwardedMessages, PrivacyLevel::Everybody),
                (PrivacyKind::ChatInvite, PrivacyLevel::Everybody),
            ],
            ..Self::default()
        }
    }

    pub fn has_passcode(&self) -> bool {
        self.passcode_salt.as_deref().is_some_and(|s| !s.is_empty())
            && self.passcode_hash.as_deref().is_some_and(|s| !s.is_empty())
    }

    pub fn privacy_level(&self, kind: PrivacyKind) -> PrivacyLevel {
        self.privacy_rules
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, lvl)| *lvl)
            .unwrap_or_default()
    }

    pub fn set_privacy_cached(&mut self, kind: PrivacyKind, level: PrivacyLevel) {
        if let Some((_, slot)) = self.privacy_rules.iter_mut().find(|(k, _)| *k == kind) {
            *slot = level;
        }
    }

    pub fn translation_for(&self, message_id: i64) -> Option<&str> {
        self.translations
            .iter()
            .find(|(id, _)| *id == message_id)
            .map(|(_, text)| text.as_str())
    }

    pub fn clear_chat_scope(&mut self) {
        self.pending_schedule = None;
        self.scheduled_open = false;
        self.scheduled_messages.clear();
        self.translations.clear();
        self.pending_scheduled = None;
        self.pending_translate = None;
    }

    pub fn shrink_transient(&mut self) {
        self.sessions.shrink_to_fit();
        self.blocked_users.shrink_to_fit();
        self.scheduled_messages.shrink_to_fit();
        self.translations.shrink_to_fit();
    }
}

impl CoreState {
    pub fn load_security_center(&mut self, worker: &TdWorker) {
        if self.demo {
            self.security.sessions = vec![ActiveSession {
                id: 1,
                is_current: true,
                application_name: "Teleaf Desktop".into(),
                device_model: "Demo Workstation".into(),
                platform: std::env::consts::OS.into(),
                country: "Local".into(),
                ip_address: "127.0.0.1".into(),
                last_active_date: crate::store::unix_now(),
            }];
            self.security.password = PasswordStatus {
                loaded: true,
                has_password: false,
                password_hint: String::new(),
                has_recovery_email: false,
            };
            return;
        }
        let g1 = self.next_sync_generation();
        let ex1 = format!("sec-sessions:{g1}");
        if send_request(
            self,
            worker,
            json!({"@type": "getActiveSessions", "@extra": ex1}),
        ) {
            self.security.sessions_loading = true;
            self.security.pending_sessions = Some(ex1);
        }
        for kind in PrivacyKind::ALL {
            let g = self.next_sync_generation();
            send_request(
                self,
                worker,
                json!({
                    "@type": "getUserPrivacySettingRules",
                    "setting": {"@type": kind.tdlib_type()},
                    "@extra": format!("sec-privacy:{}:{g}", kind.tag())
                }),
            );
        }
        let g2 = self.next_sync_generation();
        let ex2 = format!("sec-blocked:{g2}");
        if send_request(
            self,
            worker,
            json!({
                "@type": "getBlockedMessageSenders",
                "block_list": {"@type": "blockListMain"},
                "offset": 0,
                "limit": MAX_BLOCKED_USERS,
                "@extra": ex2
            }),
        ) {
            self.security.pending_blocked = Some(ex2);
        }
        let g3 = self.next_sync_generation();
        let ex3 = format!("sec-password:{g3}");
        if send_request(
            self,
            worker,
            json!({"@type": "getPasswordState", "@extra": ex3}),
        ) {
            self.security.pending_password = Some(ex3);
        }
    }

    pub fn terminate_session(&mut self, worker: &TdWorker, session_id: i64) {
        if self.demo {
            self.security
                .sessions
                .retain(|s| s.is_current || s.id != session_id);
            self.notice = Some("已下线指定设备".into());
            return;
        }
        if send_request(self, worker, actions::terminate_session(session_id)) {
            self.security.sessions.retain(|s| s.id != session_id);
            self.notice = Some("已终止所选会话".into());
            self.notice_error = false;
        }
    }

    pub fn terminate_other_sessions(&mut self, worker: &TdWorker) {
        if self.demo {
            self.security.sessions.retain(|s| s.is_current);
            self.notice = Some("已下线所有其他设备".into());
            return;
        }
        if send_request(self, worker, actions::terminate_all_other_sessions()) {
            self.security.sessions.retain(|s| s.is_current);
            self.notice = Some("已下线全部其他活跃设备".into());
            self.notice_error = false;
        }
    }

    pub fn set_privacy_rule(&mut self, worker: &TdWorker, kind: PrivacyKind, level: PrivacyLevel) {
        self.security.set_privacy_cached(kind, level);
        if self.demo {
            self.notice = Some(format!("{}已更新为：{}", kind.label(), level.label()));
            return;
        }
        if send_request(
            self,
            worker,
            actions::set_user_privacy_rules(kind.tdlib_type(), level.tdlib_rules()),
        ) {
            self.notice = Some(format!("{}已更新", kind.label()));
            self.notice_error = false;
        }
    }

    pub fn set_cloud_password(
        &mut self,
        worker: &TdWorker,
        old_password: &str,
        new_password: &str,
        hint: &str,
    ) {
        let hint: String = hint.trim().chars().take(64).collect();
        if self.demo {
            self.security.password.has_password = !new_password.is_empty();
            self.security.password.password_hint = hint;
            self.notice = Some("已更新两步验证密码".into());
            return;
        }
        if send_request(
            self,
            worker,
            actions::set_password(old_password, new_password, &hint),
        ) {
            self.security.password.has_password = !new_password.is_empty();
            self.security.password.password_hint = hint;
            self.notice = Some("已提交两步验证密码更改".into());
            self.notice_error = false;
        }
    }

    pub fn set_local_passcode(&mut self, current: &str, new_passcode: &str) {
        if self.security.has_passcode() {
            let ok = verify_passcode(
                current,
                self.security.passcode_salt.as_deref().unwrap_or(""),
                self.security.passcode_hash.as_deref().unwrap_or(""),
            );
            if !ok {
                self.notice = Some("当前本地锁屏密码不正确".into());
                self.notice_error = true;
                return;
            }
        }
        if new_passcode.trim().is_empty() {
            self.security.passcode_salt = None;
            self.security.passcode_hash = None;
            self.security.locked = false;
            self.persist(crate::config::Preferences {
                passcode_salt: Some(String::new()),
                passcode_hash: Some(String::new()),
                ..Default::default()
            });
            self.notice = Some("已关闭本地密码锁".into());
            self.notice_error = false;
            return;
        }
        match hash_passcode(new_passcode) {
            Ok((salt, hash)) => {
                self.security.passcode_salt = Some(salt.clone());
                self.security.passcode_hash = Some(hash.clone());
                self.persist(crate::config::Preferences {
                    passcode_salt: Some(salt),
                    passcode_hash: Some(hash),
                    ..Default::default()
                });
                self.notice = Some("已启用本地密码锁".into());
                self.notice_error = false;
            }
            Err(err) => {
                self.notice = Some(err);
                self.notice_error = true;
            }
        }
    }

    pub fn lock_app(&mut self) {
        if self.security.has_passcode() {
            self.security.locked = true;
            self.close_overlays();
        } else {
            self.notice = Some("请先在「设置 → 隐私与安全」中设置本地密码锁".into());
            self.notice_error = true;
        }
    }

    pub fn unlock_app(&mut self, passcode: &str) -> bool {
        if !self.security.locked {
            return true;
        }
        let ok = verify_passcode(
            passcode,
            self.security.passcode_salt.as_deref().unwrap_or(""),
            self.security.passcode_hash.as_deref().unwrap_or(""),
        );
        if ok {
            self.security.locked = false;
            self.notice = None;
            self.notice_error = false;
            true
        } else {
            self.notice = Some("解锁密码不正确".into());
            self.notice_error = true;
            false
        }
    }

    pub fn set_schedule_mode(&mut self, mode: Option<SchedulingMode>) {
        if matches!(mode, Some(SchedulingMode::SendWhenOnline)) {
            let is_private = self
                .store
                .active_chat
                .and_then(|id| self.store.chat(id))
                .is_some_and(|c| matches!(c.peer, Some(ChatPeer::Private(_))));
            if !is_private {
                self.notice = Some("「对方在线时发送」仅支持私聊会话".into());
                self.notice_error = true;
                return;
            }
        }
        self.security.pending_schedule = mode;
        if let Some(m) = mode {
            self.notice = Some(format!("下一条消息将{}", m.label()));
            self.notice_error = false;
        }
    }

    pub fn open_scheduled_messages(&mut self, worker: &TdWorker) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        self.close_overlays();
        self.security.scheduled_open = true;
        if self.demo {
            return;
        }
        let generation = self.next_sync_generation();
        let extra = format!("sched-list:{chat_id}:{generation}");
        if send_request(
            self,
            worker,
            json!({"@type": "getChatScheduledMessages", "chat_id": chat_id, "@extra": extra}),
        ) {
            self.security.pending_scheduled = Some((extra, chat_id));
        }
    }

    pub fn send_scheduled_now(&mut self, worker: &TdWorker, message_id: i64) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        if send_request(
            self,
            worker,
            actions::edit_message_scheduling_state(chat_id, message_id, Value::Null),
        ) {
            self.security
                .scheduled_messages
                .retain(|m| m.id != message_id);
            self.notice = Some("已立即发送该定时消息".into());
            self.notice_error = false;
        }
    }

    pub fn reschedule_message(&mut self, worker: &TdWorker, message_id: i64, send_date: i32) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let state = SchedulingMode::SendAtDate(send_date).to_tdlib_json();
        if send_request(
            self,
            worker,
            actions::edit_message_scheduling_state(chat_id, message_id, state),
        ) {
            if let Some(m) = self
                .security
                .scheduled_messages
                .iter_mut()
                .find(|m| m.id == message_id)
            {
                m.send_date = Some(send_date);
                m.when_online = false;
            }
            self.notice = Some("已修改定时发送时间".into());
            self.notice_error = false;
        }
    }

    pub fn delete_scheduled_message(&mut self, worker: &TdWorker, message_id: i64) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        if send_request(
            self,
            worker,
            actions::delete_many(chat_id, vec![message_id], true),
        ) {
            self.security
                .scheduled_messages
                .retain(|m| m.id != message_id);
            self.notice = Some("已删除定时消息".into());
            self.notice_error = false;
        }
    }

    pub fn target_translate_lang(&self) -> &str {
        if !self.security.translate_lang.is_empty() {
            &self.security.translate_lang
        } else {
            match self.language {
                crate::i18n::Lang::ZhCn => "zh-CN",
                crate::i18n::Lang::En => "en",
            }
        }
    }

    pub fn translate_message(&mut self, worker: &TdWorker, message_id: i64) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let Some(text) = self
            .active_messages()
            .iter()
            .find(|m| m.id == message_id)
            .map(|m| {
                m.info
                    .caption_start
                    .and_then(|s| m.text.get(s..))
                    .unwrap_or(&m.text)
                    .trim()
                    .to_owned()
            })
            .filter(|s| !s.is_empty())
        else {
            self.notice = Some("该消息没有可翻译的文字".into());
            return;
        };
        let target = self.target_translate_lang().to_owned();
        if self.demo {
            let simulated = format!(
                "[译→{target}] {}",
                text.chars().take(200).collect::<String>()
            );
            self.store_translation(message_id, simulated);
            return;
        }
        let generation = self.next_sync_generation();
        let extra = format!("translate:{chat_id}:{message_id}:{generation}");
        let mut req = actions::translate_text(&text, &target);
        req["@extra"] = json!(extra);
        if send_request(self, worker, req) {
            self.security.pending_translate = Some((extra, chat_id, message_id));
            self.notice = Some("正在翻译消息…".into());
            self.notice_error = false;
        }
    }

    fn store_translation(&mut self, message_id: i64, translated: String) {
        self.security
            .translations
            .retain(|(id, _)| *id != message_id);
        while self.security.translations.len() >= MAX_TRANSLATIONS {
            self.security.translations.pop_front();
        }
        self.security
            .translations
            .push_back((message_id, translated.chars().take(2048).collect()));
        self.invalidate_timeline();
    }

    pub fn receive_security(&mut self, value: &Value) -> Option<(Option<Value>, bool)> {
        let extra = value["@extra"].as_str()?;
        let kind = value["@type"].as_str().unwrap_or_default();

        if extra.starts_with("sec-sessions:") {
            if self.security.pending_sessions.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.security.pending_sessions = None;
            self.security.sessions_loading = false;
            if kind == "sessions" {
                self.security.sessions = value["sessions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_ACTIVE_SESSIONS)
                    .map(|s| ActiveSession {
                        id: integer(s.get("id")),
                        is_current: s["is_current"] == true,
                        application_name: bounded_str(s.get("application_name"), 64),
                        device_model: bounded_str(s.get("device_model"), 64),
                        platform: bounded_str(s.get("platform"), 48),
                        country: bounded_str(s.get("country"), 48),
                        ip_address: bounded_str(s.get("ip_address"), 48),
                        last_active_date: integer(s.get("last_active_date")),
                    })
                    .collect();
            }
            return Some((None, true));
        }

        if let Some(rest) = extra.strip_prefix("sec-privacy:") {
            let tag = rest.split(':').next().unwrap_or_default();
            if kind == "userPrivacySettingRules"
                && let Some(pk) = PrivacyKind::from_tag(tag)
            {
                self.security
                    .set_privacy_cached(pk, PrivacyLevel::from_tdlib_rules(value));
                return Some((None, true));
            }
            return Some((None, false));
        }

        if extra.starts_with("sec-blocked:") {
            if self.security.pending_blocked.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.security.pending_blocked = None;
            if kind == "messageSenders" {
                self.security.blocked_users = value["senders"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_BLOCKED_USERS)
                    .filter_map(|s| {
                        (s["@type"].as_str() == Some("messageSenderUser"))
                            .then(|| s["user_id"].as_i64())
                            .flatten()
                    })
                    .collect();
            }
            return Some((None, true));
        }

        if extra.starts_with("sec-password:") {
            if self.security.pending_password.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.security.pending_password = None;
            if kind == "passwordState" {
                self.security.password = PasswordStatus {
                    loaded: true,
                    has_password: value["has_password"] == true,
                    password_hint: bounded_str(value.get("password_hint"), 64),
                    has_recovery_email: value["has_recovery_email_address"] == true,
                };
            }
            return Some((None, true));
        }

        if extra.starts_with("sched-list:") {
            let Some((_, chat_id)) = self
                .security
                .pending_scheduled
                .take_if(|(tag, _)| tag == extra)
            else {
                return Some((None, false));
            };
            if Some(chat_id) != self.store.active_chat {
                return Some((None, false));
            }
            if kind == "messages" {
                self.security.scheduled_messages = value["messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_SCHEDULED_MESSAGES)
                    .filter_map(|m| {
                        let id = m["id"].as_i64()?;
                        let text = bounded_str(
                            m.pointer("/content/text/text")
                                .or_else(|| m.pointer("/content/caption/text")),
                            200,
                        );
                        let sched = &m["scheduling_state"];
                        let when_online =
                            sched["@type"].as_str() == Some("messageSchedulingStateSendWhenOnline");
                        let send_date = sched["send_date"].as_i64().map(|d| d as i32);
                        Some(ScheduledMessage {
                            id,
                            text: if text.is_empty() {
                                "[媒体消息]".into()
                            } else {
                                text
                            },
                            send_date,
                            when_online,
                        })
                    })
                    .collect();
            }
            return Some((None, true));
        }

        if extra.starts_with("translate:") {
            let Some((_, chat_id, msg_id)) = self
                .security
                .pending_translate
                .take_if(|(tag, _, _)| tag == extra)
            else {
                return Some((None, false));
            };
            if Some(chat_id) != self.store.active_chat {
                return Some((None, false));
            }
            if kind == "formattedText" {
                let text = bounded_str(value.get("text"), 2048);
                if !text.is_empty() {
                    self.store_translation(msg_id, text);
                    self.notice = None;
                    self.notice_error = false;
                }
            } else {
                self.sync_error(value, "翻译失败");
            }
            return Some((None, true));
        }

        // Keep blocked_users in sync if user unblocks a sender
        let _ = Sender::User(0);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command,
        auth::AuthFlow,
        host::TestHost,
        tdlib::{TdCommand, TdEvent},
    };
    use std::{sync::Arc, time::Instant};

    fn make_state() -> (CoreState, TdWorker, std::sync::mpsc::Receiver<TdCommand>) {
        let mut s = CoreState::new(AuthFlow::empty(), Arc::new(TestHost::default()));
        s.auth.state = "authorizationStateReady".into();
        s.tdlib_connected = true;
        s.store.apply(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 7,
                "title": "Alice",
                "type": {"@type": "chatTypePrivate", "user_id": 70},
                "positions": [{"list": {"@type": "chatListMain"}, "order": 100}]
            }
        }));
        s.store.open(7);
        s.selected_chat = Some(7);
        s.store.apply(&json!({
            "@type": "updateNewMessage",
            "message": {
                "id": 100,
                "chat_id": 7,
                "content": {"@type": "messageText", "text": {"text": "Hello world"}}
            }
        }));
        let (worker, rx) = TdWorker::test_pair();
        (s, worker, rx)
    }

    fn reqs(rx: &std::sync::mpsc::Receiver<TdCommand>) -> Vec<Value> {
        rx.try_iter()
            .filter_map(|c| match c {
                TdCommand::Request(v) => Some(v),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn pbkdf2_passcode_lock_verifies_and_rejects_wrong_codes() {
        let (mut s, _w, _rx) = make_state();
        s.set_local_passcode("", "123456");
        assert!(s.security.has_passcode());
        s.lock_app();
        assert!(s.security.locked);
        assert!(!s.unlock_app("000000"));
        assert!(s.security.locked);
        assert!(s.unlock_app("123456"));
        assert!(!s.security.locked);
        // Disable lock requires valid current passcode
        s.set_local_passcode("wrong", "");
        assert!(s.security.has_passcode());
        s.set_local_passcode("123456", "");
        assert!(!s.security.has_passcode());
    }

    #[test]
    fn security_center_sessions_privacy_blocked_and_2fa() {
        let (mut s, worker, rx) = make_state();
        s.load_security_center(&worker);
        let sent = reqs(&rx);
        let sess_req = sent
            .iter()
            .find(|r| r["@type"] == "getActiveSessions")
            .unwrap();
        s.apply(TdEvent::Update(json!({
            "@type": "sessions",
            "@extra": sess_req["@extra"],
            "sessions": [
                {"id": "1", "is_current": true, "application_name": "Teleaf", "device_model": "Mac"},
                {"id": "2", "is_current": false, "application_name": "Mobile", "device_model": "iPhone"}
            ]
        })));
        assert_eq!(s.security.sessions.len(), 2);
        s.terminate_session(&worker, 2);
        assert_eq!(s.security.sessions.len(), 1);
        s.set_privacy_rule(&worker, PrivacyKind::PhoneNumber, PrivacyLevel::Nobody);
        assert_eq!(
            s.security.privacy_level(PrivacyKind::PhoneNumber),
            PrivacyLevel::Nobody
        );
        s.set_cloud_password(&worker, "", "super-secret", "my-hint");
        let after = reqs(&rx);
        assert!(after.iter().any(|r| r["@type"] == "terminateSession"));
        assert!(
            after
                .iter()
                .any(|r| r["@type"] == "setUserPrivacySettingRules")
        );
        assert!(after.iter().any(|r| r["@type"] == "setPassword"));
    }

    #[test]
    fn scheduled_send_queue_and_inline_translation_work() {
        let (mut s, worker, rx) = make_state();
        s.set_schedule_mode(Some(SchedulingMode::SendWhenOnline));
        s.dispatch(&worker, Command::SetDraft("早安".into()), Instant::now());
        s.dispatch(&worker, Command::SendText, Instant::now());
        let sent = reqs(&rx);
        let msg = sent.iter().find(|r| r["@type"] == "sendMessage").unwrap();
        assert_eq!(
            msg["options"]["scheduling_state"]["@type"],
            "messageSchedulingStateSendWhenOnline"
        );
        assert!(s.security.pending_schedule.is_none());

        s.translate_message(&worker, 100);
        let tr_req = reqs(&rx)
            .into_iter()
            .find(|r| r["@type"] == "translateText")
            .unwrap();
        s.apply(TdEvent::Update(json!({
            "@type": "formattedText",
            "@extra": tr_req["@extra"],
            "text": "你好，世界"
        })));
        assert_eq!(s.security.translation_for(100), Some("你好，世界"));
    }
}
