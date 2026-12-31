//! Bounded Phase 2 social, profile, contacts, group admin, and chat folder management.
use crate::{
    CoreState, TdWorker, actions, send_request,
    store::{ChatPeer, Sender, integer, unix_now},
};
use serde_json::{Value, json};
use std::path::Path;

pub const MAX_CONTACTS: usize = 256;
pub const MAX_GROUP_MEMBERS: usize = 64;
pub const MAX_INVITE_LINKS: usize = 32;
pub const MAX_JOIN_REQUESTS: usize = 32;
pub const MAX_FOLDER_CHATS: usize = 100;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactEntry {
    pub user_id: i64,
    pub name: String,
    pub username: String,
    pub phone: String,
    pub avatar_file_id: Option<i32>,
    pub online: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdminRole {
    Creator,
    Administrator,
    Restricted,
    Banned,
    Left,
    Member,
}

impl AdminRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Creator => "群主",
            Self::Administrator => "管理员",
            Self::Restricted => "已禁言",
            Self::Banned => "已封禁",
            Self::Left => "已离开",
            Self::Member => "成员",
        }
    }

    fn from_json(v: &Value) -> Self {
        match v["@type"].as_str().unwrap_or_default() {
            "chatMemberStatusCreator" => Self::Creator,
            "chatMemberStatusAdministrator" => Self::Administrator,
            "chatMemberStatusRestricted" => Self::Restricted,
            "chatMemberStatusBanned" => Self::Banned,
            "chatMemberStatusLeft" => Self::Left,
            _ => Self::Member,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupMemberEntry {
    pub user_id: i64,
    pub name: String,
    pub username: String,
    pub avatar_file_id: Option<i32>,
    pub role: AdminRole,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteLinkEntry {
    pub invite_link: String,
    pub name: String,
    pub member_count: i32,
    pub pending_join_request_count: i32,
    pub creates_join_request: bool,
    pub is_primary: bool,
    pub is_revoked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinRequestEntry {
    pub user_id: i64,
    pub name: String,
    pub bio: String,
    pub date: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderDraft {
    pub folder_id: Option<i32>,
    pub name: String,
    pub included_chat_ids: Vec<i64>,
    pub excluded_chat_ids: Vec<i64>,
    pub include_contacts: bool,
    pub include_non_contacts: bool,
    pub include_bots: bool,
    pub include_groups: bool,
    pub include_channels: bool,
    pub exclude_muted: bool,
    pub exclude_read: bool,
    pub exclude_archived: bool,
}

impl Default for FolderDraft {
    fn default() -> Self {
        Self {
            folder_id: None,
            name: String::new(),
            included_chat_ids: Vec::new(),
            excluded_chat_ids: Vec::new(),
            include_contacts: false,
            include_non_contacts: false,
            include_bots: false,
            include_groups: false,
            include_channels: false,
            exclude_muted: false,
            exclude_read: false,
            exclude_archived: true,
        }
    }
}

impl FolderDraft {
    pub fn to_tdlib_json(&self) -> Value {
        let name: String = self.name.trim().chars().take(12).collect();
        let included: Vec<i64> = self
            .included_chat_ids
            .iter()
            .copied()
            .take(MAX_FOLDER_CHATS)
            .collect();
        let excluded: Vec<i64> = self
            .excluded_chat_ids
            .iter()
            .copied()
            .take(MAX_FOLDER_CHATS)
            .collect();
        json!({
            "@type": "chatFolder",
            "name": {
                "@type": "chatFolderName",
                "text": {"@type": "formattedText", "text": name, "entities": []},
                "animate_custom_emoji": true
            },
            "icon": null,
            "color_id": -1,
            "is_shareable": false,
            "pinned_chat_ids": [],
            "included_chat_ids": included,
            "excluded_chat_ids": excluded,
            "exclude_muted": self.exclude_muted,
            "exclude_read": self.exclude_read,
            "exclude_archived": self.exclude_archived,
            "include_contacts": self.include_contacts,
            "include_non_contacts": self.include_non_contacts,
            "include_bots": self.include_bots,
            "include_groups": self.include_groups,
            "include_channels": self.include_channels
        })
    }

    pub fn from_tdlib_json(folder_id: i32, v: &Value) -> Self {
        let name = v
            .pointer("/name/text/text")
            .or_else(|| v.pointer("/name/text"))
            .or_else(|| v.get("title"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .take(12)
            .collect();
        let ids = |key: &str| {
            v[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .take(MAX_FOLDER_CHATS)
                .collect::<Vec<_>>()
        };
        Self {
            folder_id: Some(folder_id),
            name,
            included_chat_ids: ids("included_chat_ids"),
            excluded_chat_ids: ids("excluded_chat_ids"),
            include_contacts: v["include_contacts"] == true,
            include_non_contacts: v["include_non_contacts"] == true,
            include_bots: v["include_bots"] == true,
            include_groups: v["include_groups"] == true,
            include_channels: v["include_channels"] == true,
            exclude_muted: v["exclude_muted"] == true,
            exclude_read: v["exclude_read"] == true,
            exclude_archived: v["exclude_archived"] == true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberAction {
    Kick,
    Ban,
    Mute,
    Unrestrict,
    PromoteAdmin,
    DemoteAdmin,
}

#[derive(Default)]
pub struct SocialState {
    pub profile_loading: bool,
    pub me_photo_id: Option<i64>,
    pub contacts_open: bool,
    pub contacts_loading: bool,
    pub contact_ids: Vec<i64>,
    pub group_chat_id: Option<i64>,
    pub group_members: Vec<(i64, AdminRole)>,
    pub group_members_offset: i32,
    pub group_members_total: i32,
    pub group_members_loading: bool,
    pub group_can_manage: bool,
    pub invite_links: Vec<InviteLinkEntry>,
    pub join_requests: Vec<JoinRequestEntry>,
    pub folder_editor: Option<FolderDraft>,
    pub folder_loading: bool,
    pending_profile_me: Option<String>,
    pending_profile_full: Option<String>,
    pending_contacts: Option<String>,
    pending_create_chat: Option<String>,
    pending_members: Option<(String, i64, bool)>,
    pending_invites: Option<(String, i64)>,
    pending_join_reqs: Option<(String, i64)>,
    pending_folder_get: Option<(String, i32)>,
}

impl SocialState {
    pub fn clear_group_scope(&mut self) {
        self.group_chat_id = None;
        self.group_members.clear();
        self.group_members_offset = 0;
        self.group_members_total = 0;
        self.group_members_loading = false;
        self.group_can_manage = false;
        self.invite_links.clear();
        self.join_requests.clear();
        self.pending_members = None;
        self.pending_invites = None;
        self.pending_join_reqs = None;
    }

    pub fn shrink_transient(&mut self) {
        self.contact_ids.shrink_to_fit();
        self.group_members.shrink_to_fit();
        self.invite_links.shrink_to_fit();
        self.join_requests.shrink_to_fit();
    }
}

impl CoreState {
    pub fn load_my_profile(&mut self, worker: &TdWorker) {
        if self.demo {
            self.store.me_user_id = Some(999);
            if self.store.me_first_name.is_empty() {
                self.store.me_first_name = "演示账号".into();
                self.store.me_username = "teleaf_demo".into();
                self.store.me_bio = "Teleaf 轻量级 Telegram 原生客户端".into();
            }
            return;
        }
        let generation = self.next_sync_generation();
        let extra = format!("profile-me:{generation}");
        if send_request(self, worker, json!({"@type": "getMe", "@extra": extra})) {
            self.social.profile_loading = true;
            self.social.pending_profile_me = Some(extra);
        }
    }

    pub fn update_profile_name(&mut self, worker: &TdWorker, first: &str, last: &str) {
        let first: String = first.trim().chars().take(64).collect();
        let last: String = last.trim().chars().take(64).collect();
        if first.is_empty() {
            self.notice = Some("名字不能为空".into());
            self.notice_error = true;
            return;
        }
        if self.demo {
            self.store.me_first_name = first;
            self.store.me_last_name = last;
            self.notice = Some("已更新个人昵称".into());
            self.notice_error = false;
            return;
        }
        if send_request(self, worker, actions::set_name(&first, &last)) {
            self.store.me_first_name = first;
            self.store.me_last_name = last;
            self.notice = Some("已保存昵称".into());
            self.notice_error = false;
        }
    }

    pub fn update_profile_bio(&mut self, worker: &TdWorker, bio: &str) {
        let bio: String = bio.trim().chars().take(140).collect();
        if self.demo {
            self.store.me_bio = bio;
            self.notice = Some("已更新简介".into());
            self.notice_error = false;
            return;
        }
        if send_request(self, worker, actions::set_bio(&bio)) {
            self.store.me_bio = bio;
            self.notice = Some("已保存简介".into());
            self.notice_error = false;
        }
    }

    pub fn update_profile_username(&mut self, worker: &TdWorker, username: &str) {
        let clean: String = username
            .trim()
            .trim_start_matches('@')
            .chars()
            .take(32)
            .collect();
        if !clean.is_empty()
            && (clean.len() < 5
                || !clean
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        {
            self.notice = Some("用户名需为 5–32 位字母、数字或下划线".into());
            self.notice_error = true;
            return;
        }
        if self.demo {
            self.store.me_username = clean;
            self.notice = Some("已更新用户名".into());
            self.notice_error = false;
            return;
        }
        if send_request(self, worker, actions::set_username(&clean)) {
            self.store.me_username = clean;
            self.notice = Some("已保存用户名".into());
            self.notice_error = false;
        }
    }

    pub fn update_profile_photo(&mut self, worker: &TdWorker, path: &Path) {
        let Some(path_str) = path.to_str().filter(|_| path.is_file()) else {
            self.notice = Some("请选择有效的本地图片文件".into());
            self.notice_error = true;
            return;
        };
        if send_request(self, worker, actions::set_profile_photo(path_str)) {
            self.notice = Some("正在上传个人头像…".into());
            self.notice_error = false;
        }
    }

    pub fn delete_profile_photo(&mut self, worker: &TdWorker) {
        let Some(photo_id) = self.social.me_photo_id else {
            self.notice = Some("当前没有可删除的个人头像".into());
            return;
        };
        if send_request(self, worker, actions::delete_profile_photo(photo_id)) {
            self.social.me_photo_id = None;
            self.store.me_avatar = None;
            self.notice = Some("已删除个人头像".into());
            self.notice_error = false;
        }
    }

    pub fn open_contacts(&mut self, worker: &TdWorker) {
        self.close_overlays();
        self.social.contacts_open = true;
        if self.demo {
            self.social.contact_ids = vec![101, 102];
            self.social.contacts_loading = false;
            return;
        }
        let generation = self.next_sync_generation();
        let extra = format!("contacts-list:{generation}");
        if send_request(
            self,
            worker,
            json!({"@type": "getContacts", "@extra": extra}),
        ) {
            self.social.contacts_loading = true;
            self.social.pending_contacts = Some(extra);
        }
    }

    pub fn contacts_list(&self, query: &str) -> Vec<ContactEntry> {
        let needle = query.trim().to_lowercase();
        let now = unix_now();
        self.social
            .contact_ids
            .iter()
            .filter_map(|&uid| {
                let sender = Sender::User(uid);
                let name = self
                    .store
                    .sender_name(sender)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("用户 {uid}"));
                let username = self.store.sender_username(uid).to_owned();
                if !needle.is_empty()
                    && !name.to_lowercase().contains(&needle)
                    && !username.to_lowercase().contains(&needle)
                {
                    return None;
                }
                Some(ContactEntry {
                    user_id: uid,
                    name,
                    username,
                    phone: String::new(),
                    avatar_file_id: self.store.sender_avatar(sender).map(|a| a.file_id),
                    online: self.store.user_status(uid).is_online(now),
                })
            })
            .collect()
    }

    pub fn import_contact(&mut self, worker: &TdWorker, phone: &str, first: &str, last: &str) {
        let phone: String = phone.trim().chars().take(32).collect();
        let first: String = first.trim().chars().take(64).collect();
        let last: String = last.trim().chars().take(64).collect();
        if phone.is_empty() || first.is_empty() {
            self.notice = Some("请填写手机号和姓名".into());
            self.notice_error = true;
            return;
        }
        if send_request(
            self,
            worker,
            actions::import_contacts(&phone, &first, &last),
        ) {
            self.notice = Some("已提交添加联系人".into());
            self.notice_error = false;
            let generation = self.next_sync_generation();
            let extra = format!("contacts-list:{generation}");
            if send_request(
                self,
                worker,
                json!({"@type": "getContacts", "@extra": extra}),
            ) {
                self.social.pending_contacts = Some(extra);
            }
        }
    }

    pub fn remove_contact(&mut self, worker: &TdWorker, user_id: i64) {
        if self.demo {
            self.social.contact_ids.retain(|&id| id != user_id);
            self.notice = Some("已删除联系人".into());
            return;
        }
        if send_request(self, worker, actions::remove_contacts(vec![user_id])) {
            self.social.contact_ids.retain(|&id| id != user_id);
            self.notice = Some("已删除联系人".into());
            self.notice_error = false;
        }
    }

    pub fn start_private_chat(&mut self, worker: &TdWorker, user_id: i64) {
        if self.demo {
            self.close_overlays();
            let found = self.store.chat_ids().find(|&id| {
                self.store
                    .chat(id)
                    .is_some_and(|c| c.peer == Some(ChatPeer::Private(user_id)))
            });
            if let Some(chat_id) = found {
                self.select_chat(worker, chat_id);
            }
            return;
        }
        let generation = self.next_sync_generation();
        let extra = format!("create-chat:{generation}");
        if send_request(
            self,
            worker,
            json!({"@type": "createPrivateChat", "user_id": user_id, "force": true, "@extra": extra}),
        ) {
            self.social.pending_create_chat = Some(extra);
            self.close_overlays();
        }
    }

    pub fn create_basic_group(&mut self, worker: &TdWorker, title: &str, user_ids: Vec<i64>) {
        let title: String = title.trim().chars().take(128).collect();
        if title.is_empty() {
            self.notice = Some("请输入群组名称".into());
            self.notice_error = true;
            return;
        }
        let generation = self.next_sync_generation();
        let extra = format!("create-chat:{generation}");
        let mut req = actions::create_new_basic_group_chat(user_ids, &title);
        req["@extra"] = json!(extra);
        if send_request(self, worker, req) {
            self.social.pending_create_chat = Some(extra);
            self.close_overlays();
            self.notice = Some("正在创建群组…".into());
            self.notice_error = false;
        }
    }

    pub fn create_supergroup(
        &mut self,
        worker: &TdWorker,
        title: &str,
        description: &str,
        is_channel: bool,
        is_forum: bool,
    ) {
        let title: String = title.trim().chars().take(128).collect();
        let description: String = description.trim().chars().take(255).collect();
        if title.is_empty() {
            self.notice = Some(if is_channel {
                "请输入频道名称".into()
            } else {
                "请输入群组名称".into()
            });
            self.notice_error = true;
            return;
        }
        let generation = self.next_sync_generation();
        let extra = format!("create-chat:{generation}");
        let mut req =
            actions::create_new_supergroup_chat(&title, is_forum, is_channel, &description);
        req["@extra"] = json!(extra);
        if send_request(self, worker, req) {
            self.social.pending_create_chat = Some(extra);
            self.close_overlays();
            self.notice = Some(if is_channel {
                "正在创建频道…".into()
            } else {
                "正在创建超级群…".into()
            });
            self.notice_error = false;
        }
    }

    pub fn create_forum_topic(&mut self, worker: &TdWorker, name: &str) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let name: String = name.trim().chars().take(64).collect();
        if name.is_empty() {
            self.notice = Some("请输入话题名称".into());
            self.notice_error = true;
            return;
        }
        if send_request(self, worker, actions::create_forum_topic(chat_id, &name)) {
            self.notice = Some(format!("已创建话题「{name}」"));
            self.notice_error = false;
            self.request_forum_topics(worker, chat_id);
        }
    }

    pub fn edit_forum_topic(&mut self, worker: &TdWorker, topic_id: i64, name: &str) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let name: String = name.trim().chars().take(64).collect();
        if name.is_empty() {
            return;
        }
        if send_request(
            self,
            worker,
            actions::edit_forum_topic(chat_id, topic_id, &name),
        ) {
            self.notice = Some("已更新话题名称".into());
            self.notice_error = false;
            self.request_forum_topics(worker, chat_id);
        }
    }

    pub fn toggle_forum_topic_closed(&mut self, worker: &TdWorker, topic_id: i64, closed: bool) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        if send_request(
            self,
            worker,
            actions::toggle_forum_topic_closed(chat_id, topic_id, closed),
        ) {
            self.notice = Some(if closed {
                "已关闭话题".into()
            } else {
                "已重新打开话题".into()
            });
            self.notice_error = false;
            self.request_forum_topics(worker, chat_id);
        }
    }

    pub fn load_group_members(&mut self, worker: &TdWorker, more: bool) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let Some(peer) = self.store.chat(chat_id).and_then(|c| c.peer) else {
            return;
        };
        if self.social.group_chat_id != Some(chat_id) {
            self.social.clear_group_scope();
            self.social.group_chat_id = Some(chat_id);
        }
        let offset = if more {
            self.social.group_members_offset
        } else {
            0
        };
        match peer {
            ChatPeer::Supergroup(sg_id) => {
                let generation = self.next_sync_generation();
                let extra = format!("group-members:{chat_id}:{generation}");
                let mut req = actions::get_supergroup_members(sg_id, offset, MAX_GROUP_MEMBERS);
                req["@extra"] = json!(extra);
                if send_request(self, worker, req) {
                    self.social.group_members_loading = true;
                    self.social.pending_members = Some((extra, chat_id, more));
                }
            }
            ChatPeer::BasicGroup(bg_id) => {
                let generation = self.next_sync_generation();
                let extra = format!("group-basic-full:{chat_id}:{generation}");
                if send_request(
                    self,
                    worker,
                    json!({"@type": "getBasicGroupFullInfo", "basic_group_id": bg_id, "@extra": extra}),
                ) {
                    self.social.group_members_loading = true;
                    self.social.pending_members = Some((extra, chat_id, false));
                }
            }
            ChatPeer::Private(_) => {}
        }
    }

    pub fn group_member_entries(&self) -> Vec<GroupMemberEntry> {
        if self.social.group_chat_id != self.store.active_chat {
            return Vec::new();
        }
        self.social
            .group_members
            .iter()
            .map(|&(uid, role)| {
                let sender = Sender::User(uid);
                let name = self
                    .store
                    .sender_name(sender)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("用户 {uid}"));
                let username = self.store.sender_username(uid).to_owned();
                let avatar_file_id = self.store.sender_avatar(sender).map(|a| a.file_id);
                GroupMemberEntry {
                    user_id: uid,
                    name,
                    username,
                    avatar_file_id,
                    role,
                }
            })
            .collect()
    }

    pub fn set_group_member_action(
        &mut self,
        worker: &TdWorker,
        user_id: i64,
        action: MemberAction,
    ) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let status = match action {
            MemberAction::Kick => json!({"@type": "chatMemberStatusLeft"}),
            MemberAction::Ban => json!({"@type": "chatMemberStatusBanned", "banned_until_date": 0}),
            MemberAction::Mute => json!({
                "@type": "chatMemberStatusRestricted",
                "is_member": true,
                "restricted_until_date": 0,
                "permissions": {
                    "@type": "chatPermissions",
                    "can_send_basic_messages": false,
                    "can_send_audios": false,
                    "can_send_documents": false,
                    "can_send_photos": false,
                    "can_send_videos": false,
                    "can_send_video_notes": false,
                    "can_send_voice_notes": false,
                    "can_send_polls": false,
                    "can_send_other_messages": false,
                    "can_add_link_previews": false,
                    "can_change_info": false,
                    "can_invite_users": false,
                    "can_pin_messages": false,
                    "can_create_topics": false
                }
            }),
            MemberAction::Unrestrict | MemberAction::DemoteAdmin => {
                json!({"@type": "chatMemberStatusMember"})
            }
            MemberAction::PromoteAdmin => json!({
                "@type": "chatMemberStatusAdministrator",
                "custom_title": "",
                "can_be_edited": true,
                "rights": {
                    "@type": "chatAdministratorRights",
                    "can_manage_chat": true,
                    "can_change_info": false,
                    "can_post_messages": true,
                    "can_edit_messages": false,
                    "can_delete_messages": true,
                    "can_invite_users": true,
                    "can_restrict_members": true,
                    "can_pin_messages": true,
                    "can_manage_topics": false,
                    "can_promote_members": false,
                    "can_manage_video_chats": false,
                    "can_post_stories": false,
                    "can_edit_stories": false,
                    "can_delete_stories": false,
                    "is_anonymous": false
                }
            }),
        };
        if send_request(
            self,
            worker,
            actions::set_chat_member_status(chat_id, user_id, status),
        ) {
            if matches!(action, MemberAction::Kick | MemberAction::Ban) {
                self.social.group_members.retain(|(uid, _)| *uid != user_id);
            } else if let Some((_, role)) = self
                .social
                .group_members
                .iter_mut()
                .find(|(uid, _)| *uid == user_id)
            {
                *role = match action {
                    MemberAction::Mute => AdminRole::Restricted,
                    MemberAction::PromoteAdmin => AdminRole::Administrator,
                    _ => AdminRole::Member,
                };
            }
            self.notice = Some("已更新群成员权限".into());
            self.notice_error = false;
        }
    }

    pub fn update_chat_info(
        &mut self,
        worker: &TdWorker,
        title: Option<&str>,
        description: Option<&str>,
        photo: Option<&Path>,
    ) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        if let Some(title) = title.map(str::trim).filter(|s| !s.is_empty()) {
            let clean: String = title.chars().take(128).collect();
            if send_request(self, worker, actions::set_chat_title(chat_id, &clean)) {
                self.notice = Some("已更新会话名称".into());
                self.notice_error = false;
            }
        }
        if let Some(desc) = description {
            let clean: String = desc.trim().chars().take(255).collect();
            if send_request(self, worker, actions::set_chat_description(chat_id, &clean)) {
                self.notice = Some("已更新会话简介".into());
                self.notice_error = false;
            }
        }
        if let Some(path) = photo
            && let Some(path_str) = path.to_str().filter(|_| path.is_file())
            && send_request(self, worker, actions::set_chat_photo(chat_id, path_str))
        {
            self.notice = Some("正在更新群头像…".into());
            self.notice_error = false;
        }
    }

    pub fn load_invite_links(&mut self, worker: &TdWorker) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let creator_id = self.store.me_user_id.unwrap_or(0);
        let generation = self.next_sync_generation();
        let extra = format!("invite-links:{chat_id}:{generation}");
        let mut req = actions::get_chat_invite_links(chat_id, creator_id, MAX_INVITE_LINKS);
        req["@extra"] = json!(extra);
        if send_request(self, worker, req) {
            self.social.pending_invites = Some((extra, chat_id));
        }
    }

    pub fn create_invite_link(
        &mut self,
        worker: &TdWorker,
        name: &str,
        creates_join_request: bool,
    ) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let name: String = name.trim().chars().take(32).collect();
        let generation = self.next_sync_generation();
        let extra = format!("create-invite:{chat_id}:{generation}");
        let mut req = actions::create_chat_invite_link(chat_id, &name, creates_join_request);
        req["@extra"] = json!(extra);
        if send_request(self, worker, req) {
            self.notice = Some("已创建邀请链接".into());
            self.notice_error = false;
        }
    }

    pub fn load_join_requests(&mut self, worker: &TdWorker) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        let generation = self.next_sync_generation();
        let extra = format!("join-requests:{chat_id}:{generation}");
        let mut req = actions::get_chat_join_requests(chat_id, MAX_JOIN_REQUESTS);
        req["@extra"] = json!(extra);
        if send_request(self, worker, req) {
            self.social.pending_join_reqs = Some((extra, chat_id));
        }
    }

    pub fn process_join_request(&mut self, worker: &TdWorker, user_id: i64, approve: bool) {
        let Some(chat_id) = self.store.active_chat else {
            return;
        };
        if send_request(
            self,
            worker,
            actions::process_chat_join_request(chat_id, user_id, approve),
        ) {
            self.social.join_requests.retain(|r| r.user_id != user_id);
            self.notice = Some(if approve {
                "已通过入群申请".into()
            } else {
                "已拒绝入群申请".into()
            });
            self.notice_error = false;
        }
    }

    pub fn open_folder_editor(&mut self, worker: &TdWorker, folder_id: Option<i32>) {
        self.close_overlays();
        match folder_id {
            None => {
                self.social.folder_editor = Some(FolderDraft::default());
                self.social.folder_loading = false;
            }
            Some(id) => {
                let mut draft = FolderDraft {
                    folder_id: Some(id),
                    ..Default::default()
                };
                if let Some(f) = self
                    .store
                    .folders
                    .iter()
                    .find(|f| f.list == crate::store::ChatList::Folder(id))
                {
                    draft.name = f.name.chars().take(12).collect();
                }
                self.social.folder_editor = Some(draft);
                if !self.demo {
                    let generation = self.next_sync_generation();
                    let extra = format!("folder-get:{id}:{generation}");
                    if send_request(
                        self,
                        worker,
                        json!({"@type": "getChatFolder", "chat_folder_id": id, "@extra": extra}),
                    ) {
                        self.social.folder_loading = true;
                        self.social.pending_folder_get = Some((extra, id));
                    }
                }
            }
        }
    }

    pub fn save_chat_folder(&mut self, worker: &TdWorker, draft: FolderDraft) {
        let name = draft.name.trim();
        if name.is_empty() {
            self.notice = Some("请输入文件夹名称（最多 12 字）".into());
            self.notice_error = true;
            return;
        }
        let req = match draft.folder_id {
            Some(id) => actions::edit_chat_folder(id, draft.to_tdlib_json()),
            None => actions::create_chat_folder(draft.to_tdlib_json()),
        };
        if send_request(self, worker, req) {
            self.social.folder_editor = None;
            self.social.folder_loading = false;
            self.notice = Some(if draft.folder_id.is_some() {
                "已保存聊天文件夹".into()
            } else {
                "已创建聊天文件夹".into()
            });
            self.notice_error = false;
        }
    }

    pub fn delete_chat_folder(&mut self, worker: &TdWorker, folder_id: i32) {
        if send_request(self, worker, actions::delete_chat_folder(folder_id)) {
            if self
                .social
                .folder_editor
                .as_ref()
                .is_some_and(|d| d.folder_id == Some(folder_id))
            {
                self.social.folder_editor = None;
            }
            self.notice = Some("已删除聊天文件夹".into());
            self.notice_error = false;
        }
    }

    pub fn reorder_chat_folders(&mut self, worker: &TdWorker, folder_ids: Vec<i32>) {
        if folder_ids.is_empty() {
            return;
        }
        if send_request(self, worker, actions::reorder_chat_folders(folder_ids)) {
            self.notice = Some("已更新文件夹顺序".into());
            self.notice_error = false;
        }
    }

    pub fn receive_social(&mut self, value: &Value) -> Option<(Option<Value>, bool)> {
        let extra = value["@extra"].as_str()?;
        let kind = value["@type"].as_str().unwrap_or_default();

        if extra.starts_with("profile-me:") {
            if self.social.pending_profile_me.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.social.pending_profile_me = None;
            if kind == "user" {
                self.store.apply_me(value);
                if let Some(uid) = self.store.me_user_id {
                    let generation = self.next_sync_generation();
                    let next = format!("profile-full:{generation}");
                    self.social.pending_profile_full = Some(next.clone());
                    return Some((
                        Some(json!({"@type": "getUserFullInfo", "user_id": uid, "@extra": next})),
                        true,
                    ));
                }
            }
            self.social.profile_loading = false;
            return Some((None, true));
        }

        if extra.starts_with("profile-full:") {
            if self.social.pending_profile_full.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.social.pending_profile_full = None;
            self.social.profile_loading = false;
            if kind == "userFullInfo" {
                self.store.me_bio = bounded_str(value.pointer("/bio/text"), 512);
                self.social.me_photo_id = value
                    .pointer("/photo/id")
                    .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
                    .filter(|id| *id != 0);
            }
            return Some((None, true));
        }

        if extra.starts_with("contacts-list:") {
            if self.social.pending_contacts.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.social.pending_contacts = None;
            self.social.contacts_loading = false;
            if kind == "users" {
                self.social.contact_ids = value["user_ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_i64)
                    .filter(|id| *id > 0)
                    .take(MAX_CONTACTS)
                    .collect();
            }
            return Some((None, true));
        }

        if extra.starts_with("create-chat:") {
            if self.social.pending_create_chat.as_deref() != Some(extra) {
                return Some((None, false));
            }
            self.social.pending_create_chat = None;
            if kind == "chat"
                && let Some(id) = value["id"].as_i64().filter(|id| *id != 0)
            {
                self.store.merge_open_chat(id, value, true);
                self.selected_chat = Some(id);
                let mut open_reqs = self.open_selected();
                let first = open_reqs.drain(..1).next();
                self.notice = Some("已创建并打开会话".into());
                self.notice_error = false;
                return Some((first, true));
            }
            self.sync_error(value, "创建会话失败");
            return Some((None, true));
        }

        if extra.starts_with("group-members:") || extra.starts_with("group-basic-full:") {
            let Some((_, chat_id, append)) = self
                .social
                .pending_members
                .take_if(|(tag, _, _)| tag == extra)
            else {
                return Some((None, false));
            };
            self.social.group_members_loading = false;
            if Some(chat_id) != self.store.active_chat {
                return Some((None, false));
            }
            let list = match kind {
                "chatMembers" => {
                    self.social.group_members_total =
                        integer(value.get("total_count")).max(0) as i32;
                    value["members"].as_array()
                }
                "basicGroupFullInfo" => {
                    if let Some(chat) = self.store.chat_mut_by_id(chat_id) {
                        chat.cache_group_commands(value);
                    }
                    self.social.group_members_total =
                        value["members"].as_array().map_or(0, Vec::len) as i32;
                    value["members"].as_array()
                }
                _ => None,
            };
            if let Some(members) = list {
                if !append {
                    self.social.group_members.clear();
                    self.social.group_members_offset = 0;
                }
                let me = self.store.me_user_id;
                for m in members.iter().take(MAX_GROUP_MEMBERS) {
                    if m.pointer("/member_id/@type").and_then(Value::as_str)
                        != Some("messageSenderUser")
                    {
                        continue;
                    }
                    let Some(uid) = m.pointer("/member_id/user_id").and_then(Value::as_i64) else {
                        continue;
                    };
                    let role = AdminRole::from_json(&m["status"]);
                    if Some(uid) == me
                        && matches!(role, AdminRole::Creator | AdminRole::Administrator)
                    {
                        self.social.group_can_manage = true;
                    }
                    if self.social.group_members.len() < MAX_GROUP_MEMBERS * 2
                        && !self.social.group_members.iter().any(|(id, _)| *id == uid)
                    {
                        self.social.group_members.push((uid, role));
                    }
                }
                self.social.group_members_offset = self.social.group_members.len() as i32;
            }
            return Some((None, true));
        }

        if extra.starts_with("invite-links:") {
            let Some((_, chat_id)) = self.social.pending_invites.take_if(|(tag, _)| tag == extra)
            else {
                return Some((None, false));
            };
            if Some(chat_id) != self.store.active_chat {
                return Some((None, false));
            }
            if kind == "chatInviteLinks" {
                self.social.invite_links = value["invite_links"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_INVITE_LINKS)
                    .filter_map(|item| {
                        let invite_link = bounded_str(item.get("invite_link"), 256);
                        (!invite_link.is_empty()).then(|| InviteLinkEntry {
                            invite_link,
                            name: bounded_str(item.get("name"), 48),
                            member_count: integer(item.get("member_count")).max(0) as i32,
                            pending_join_request_count: integer(
                                item.get("pending_join_request_count"),
                            )
                            .max(0) as i32,
                            creates_join_request: item["creates_join_request"] == true,
                            is_primary: item["is_primary"] == true,
                            is_revoked: item["is_revoked"] == true,
                        })
                    })
                    .collect();
            }
            return Some((None, true));
        }

        if extra.starts_with("create-invite:") {
            if kind == "chatInviteLink" {
                let invite_link = bounded_str(value.get("invite_link"), 256);
                if !invite_link.is_empty() && self.social.invite_links.len() < MAX_INVITE_LINKS {
                    self.social.invite_links.insert(
                        0,
                        InviteLinkEntry {
                            invite_link,
                            name: bounded_str(value.get("name"), 48),
                            member_count: 0,
                            pending_join_request_count: 0,
                            creates_join_request: value["creates_join_request"] == true,
                            is_primary: value["is_primary"] == true,
                            is_revoked: false,
                        },
                    );
                }
            }
            return Some((None, true));
        }

        if extra.starts_with("join-requests:") {
            let Some((_, chat_id)) = self
                .social
                .pending_join_reqs
                .take_if(|(tag, _)| tag == extra)
            else {
                return Some((None, false));
            };
            if Some(chat_id) != self.store.active_chat {
                return Some((None, false));
            }
            if kind == "chatJoinRequests" {
                self.social.join_requests = value["requests"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_JOIN_REQUESTS)
                    .filter_map(|item| {
                        let uid = item["user_id"].as_i64()?;
                        let name = self
                            .store
                            .sender_name(Sender::User(uid))
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("用户 {uid}"));
                        Some(JoinRequestEntry {
                            user_id: uid,
                            name,
                            bio: bounded_str(item.get("bio"), 160),
                            date: integer(item.get("date")),
                        })
                    })
                    .collect();
            }
            return Some((None, true));
        }

        if extra.starts_with("folder-get:") {
            let Some((_, folder_id)) = self
                .social
                .pending_folder_get
                .take_if(|(tag, _)| tag == extra)
            else {
                return Some((None, false));
            };
            self.social.folder_loading = false;
            if kind == "chatFolder" {
                self.social.folder_editor = Some(FolderDraft::from_tdlib_json(folder_id, value));
            }
            return Some((None, true));
        }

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

    fn state_pair() -> (CoreState, TdWorker, std::sync::mpsc::Receiver<TdCommand>) {
        let mut s = CoreState::new(AuthFlow::empty(), Arc::new(TestHost::default()));
        s.auth.state = "authorizationStateReady".into();
        s.tdlib_connected = true;
        s.store.apply(&json!({
            "@type": "updateNewChat",
            "chat": {
                "id": 50,
                "title": "开源社区",
                "type": {"@type": "chatTypeSupergroup", "supergroup_id": 500, "is_channel": false},
                "positions": [{"list": {"@type": "chatListMain"}, "order": 100}]
            }
        }));
        s.store.open(50);
        s.selected_chat = Some(50);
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
    fn profile_edit_and_language_sync_requests() {
        let (mut s, worker, rx) = state_pair();
        s.load_my_profile(&worker);
        let me_req = reqs(&rx).pop().unwrap();
        assert_eq!(me_req["@type"], "getMe");
        let (full_req, _) = s.apply(TdEvent::Update(json!({
            "@type": "user",
            "@extra": me_req["@extra"],
            "id": 42,
            "first_name": "Yoisaki",
            "last_name": "Knd",
            "username": "yoisaki"
        })));
        let full_req = full_req.expect("getUserFullInfo");
        assert_eq!(full_req["@type"], "getUserFullInfo");
        s.apply(TdEvent::Update(json!({
            "@type": "userFullInfo",
            "@extra": full_req["@extra"],
            "bio": {"text": "Rust developer"},
            "photo": {"id": "7788"}
        })));
        assert_eq!(s.store.me_bio, "Rust developer");
        assert_eq!(s.social.me_photo_id, Some(7788));

        s.update_profile_name(&worker, "New", "Name");
        s.update_profile_bio(&worker, "Updated bio");
        s.update_profile_username(&worker, "new_handle");
        s.delete_profile_photo(&worker);
        let sent = reqs(&rx);
        assert!(
            sent.iter()
                .any(|r| r["@type"] == "setName" && r["first_name"] == "New")
        );
        assert!(
            sent.iter()
                .any(|r| r["@type"] == "setBio" && r["bio"] == "Updated bio")
        );
        assert!(
            sent.iter()
                .any(|r| r["@type"] == "setUsername" && r["username"] == "new_handle")
        );
        assert!(sent.iter().any(|r| r["@type"] == "deleteProfilePhoto"));
    }

    #[test]
    fn group_members_invite_links_join_requests_and_folders() {
        let (mut s, worker, rx) = state_pair();
        s.store.me_user_id = Some(1);
        s.load_group_members(&worker, false);
        let m_req = reqs(&rx)
            .into_iter()
            .find(|r| r["@type"] == "getSupergroupMembers")
            .unwrap();
        s.apply(TdEvent::Update(json!({
            "@type": "chatMembers",
            "@extra": m_req["@extra"],
            "total_count": 2,
            "members": [
                {"member_id": {"@type": "messageSenderUser", "user_id": 1}, "status": {"@type": "chatMemberStatusCreator"}},
                {"member_id": {"@type": "messageSenderUser", "user_id": 2}, "status": {"@type": "chatMemberStatusMember"}}
            ]
        })));
        assert!(s.social.group_can_manage);
        assert_eq!(s.group_member_entries().len(), 2);

        s.set_group_member_action(&worker, 2, MemberAction::PromoteAdmin);
        s.create_invite_link(&worker, "测试链接", true);
        s.process_join_request(&worker, 99, true);
        let draft = FolderDraft {
            name: "工作组".into(),
            include_groups: true,
            included_chat_ids: vec![50],
            ..Default::default()
        };
        s.save_chat_folder(&worker, draft);
        s.dispatch(
            &worker,
            Command::ReorderChatFolders(vec![2, 1]),
            Instant::now(),
        );
        let sent = reqs(&rx);
        assert!(sent.iter().any(|r| r["@type"] == "setChatMemberStatus"));
        assert!(sent.iter().any(|r| r["@type"] == "createChatInviteLink"));
        assert!(
            sent.iter()
                .any(|r| r["@type"] == "processChatJoinRequest" && r["approve"] == true)
        );
        assert!(sent.iter().any(|r| r["@type"] == "createChatFolder"));
        assert!(sent.iter().any(|r| r["@type"] == "reorderChatFolders"));
    }
}
