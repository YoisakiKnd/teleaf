//! Zero-allocation bilingual UI localization (zh-CN / en).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    ZhCn,
    En,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        let lower = code.trim().to_ascii_lowercase();
        if lower.starts_with("en") {
            Self::En
        } else {
            Self::ZhCn
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::En => "English",
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::ZhCn => Self::En,
            Self::En => Self::ZhCn,
        }
    }
}

/// Static lookup returning `&'static str` with zero heap allocation.
pub fn tr(lang: Lang, key: &'static str) -> &'static str {
    match lang {
        Lang::ZhCn => match key {
            "settings" => "设置",
            "appearance" => "外观与窗口",
            "language" => "界面语言",
            "notifications_privacy" => "通知与隐私",
            "privacy_security" => "隐私与安全",
            "storage" => "数据与存储",
            "network" => "网络与代理",
            "account" => "账号与资料",
            "shortcuts" => "快捷键",
            "about" => "关于 Teleaf",
            "profile_edit" => "编辑个人资料",
            "first_name" => "名字",
            "last_name" => "姓氏",
            "username" => "用户名",
            "bio" => "个人简介",
            "save" => "保存",
            "cancel" => "取消",
            "contacts" => "通讯录",
            "new_chat" => "新建会话",
            "new_group" => "新建群组",
            "new_channel" => "新建频道",
            "new_forum" => "新建话题群",
            "new_topic" => "新建话题",
            "folders" => "聊天文件夹",
            "folder_editor" => "编辑聊天文件夹",
            "members" => "群成员",
            "invite_links" => "邀请链接",
            "join_requests" => "入群申请",
            "search" => "搜索",
            "saved_messages" => "收藏夹",
            "send" => "发送",
            "schedule_send" => "定时发送",
            "send_when_online" => "对方在线时发送",
            "translate" => "翻译",
            "create_poll" => "发起投票",
            "active_sessions" => "活跃设备",
            "blocked_users" => "黑名单",
            "two_fa" => "两步验证",
            "passcode_lock" => "本地密码锁",
            "accounts" => "多账号切换",
            "check_updates" => "检查更新",
            "export_crash_report" => "导出脱敏崩溃报告",
            "voice_call" => "语音通话",
            "secret_chat" => "秘密聊天",
            _ => key,
        },
        Lang::En => match key {
            "settings" => "Settings",
            "appearance" => "Appearance & Window",
            "language" => "Interface Language",
            "notifications_privacy" => "Notifications & Privacy",
            "privacy_security" => "Privacy & Security",
            "storage" => "Data & Storage",
            "network" => "Network & Proxy",
            "account" => "Account & Profile",
            "shortcuts" => "Shortcuts",
            "about" => "About Teleaf",
            "profile_edit" => "Edit Profile",
            "first_name" => "First Name",
            "last_name" => "Last Name",
            "username" => "Username",
            "bio" => "Bio",
            "save" => "Save",
            "cancel" => "Cancel",
            "contacts" => "Contacts",
            "new_chat" => "New Chat",
            "new_group" => "New Group",
            "new_channel" => "New Channel",
            "new_forum" => "New Forum",
            "new_topic" => "New Topic",
            "folders" => "Chat Folders",
            "folder_editor" => "Edit Chat Folder",
            "members" => "Members",
            "invite_links" => "Invite Links",
            "join_requests" => "Join Requests",
            "search" => "Search",
            "saved_messages" => "Saved Messages",
            "send" => "Send",
            "schedule_send" => "Schedule Message",
            "send_when_online" => "Send When Online",
            "translate" => "Translate",
            "create_poll" => "Create Poll",
            "active_sessions" => "Active Sessions",
            "blocked_users" => "Blocked Users",
            "two_fa" => "Two-Step Verification",
            "passcode_lock" => "Local Passcode Lock",
            "accounts" => "Accounts",
            "check_updates" => "Check for Updates",
            "export_crash_report" => "Export Redacted Crash Report",
            "voice_call" => "Voice Call",
            "secret_chat" => "Secret Chat",
            _ => key,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_roundtrip_and_zero_alloc_lookup() {
        assert_eq!(Lang::from_code("en-US"), Lang::En);
        assert_eq!(Lang::from_code("zh-CN"), Lang::ZhCn);
        assert_eq!(Lang::from_code(""), Lang::ZhCn);
        assert_eq!(Lang::En.code(), "en");
        assert_eq!(Lang::ZhCn.code(), "zh-CN");
        assert_eq!(tr(Lang::ZhCn, "settings"), "设置");
        assert_eq!(tr(Lang::En, "settings"), "Settings");
        assert_eq!(tr(Lang::En, "folders"), "Chat Folders");
        assert_eq!(Lang::ZhCn.toggle(), Lang::En);
    }
}
