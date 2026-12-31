use super::*;
use nsh_core::Checked;
use serde_json::json;

#[test]
fn settings_expose_state_and_keep_cleanup_explicit() -> Result<(), String> {
    demo_at(360., 740., |a| {
        a.press("settings-open")?;
        a.wait_for("general")?;
        a.press("general")?;
        a.wait_for("theme-dark")?;
        a.press("theme-dark")?;
        assert_eq!(
            a.screen().accessibility_state("theme-dark")?.checked,
            Some(Checked::True)
        );
        assert_eq!(
            a.screen().accessibility_state("theme-system")?.checked,
            Some(Checked::False)
        );
        assert!(!a.shows("✓ 深色"));
        a.press("settings-up")?;
        a.press("notifications")?;
        a.press("privacy-switch")?;
        a.wait_for("收到一条新消息")?;
        a.press("notify-switch")?;
        a.wait_for("消息通知已关闭")?;
        a.press("notify-switch")?;
        a.wait_for("收到一条新消息")?;
        a.press("test-notification-btn")?;
        a.wait_for("notification-status")?;
        a.press("settings-up")?;
        a.press("storage")?;
        a.wait_for("清理缓存")?;
        assert!(!a.shows("optimize"));
        a.press("清理缓存")?;
        a.wait_for("optimize")?;
        a.press_key("escape")?;
        a.wait_for_gone("optimize", Duration::from_secs(2))?;
        a.wait_for("清理缓存")
    })
}

#[test]
fn proxy_switch_is_explicit_and_secret_cannot_cross_protocols() -> Result<(), String> {
    demo(900., |a| {
        a.press_key("mod+,")?;
        a.wait_for("proxy-open")?;
        a.press("proxy-open")?;
        a.wait_for("ProxyToggle-1")?;
        assert_eq!(
            a.screen().accessibility_state("ProxyToggle-1")?.checked,
            Some(Checked::False)
        );
        a.press("添加代理")?;
        a.press("MTProto")?;
        a.wait_for("Secret")?;
        a.type_text("proxy-field-2", "fixture-only")?;
        assert!(
            a.screen()
                .input_text("proxy-field-2")?
                .is_some_and(|s| !s.is_empty())
        );
        a.press("HTTP")?;
        a.wait_for("用户名")?;
        for field in ["proxy-field-2", "proxy-field-3"] {
            assert!(a.screen().input_text(field)?.is_some_and(str::is_empty));
        }
        a.press_key("escape")?;
        a.wait_for("未启用")?;
        assert!(!a.shows("proxy-2"));
        a.press("ProxyToggle-1")?;
        a.wait_for("已启用")?;
        assert_eq!(
            a.screen().accessibility_state("ProxyToggle-1")?.checked,
            Some(Checked::True)
        );
        a.press("ProxyToggle-1")?;
        a.wait_for("未启用")
    })
}

#[test]
fn photo_hints_follow_delivery_mode_and_exclude_gif() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["png", "jpg", "gif"].map(|ext| {
        let path = dir.path().join(format!("sample.{ext}"));
        ::image::RgbImage::new(20, 16).save(&path).unwrap();
        path
    });
    demo(960., |a| {
        a.press("chat-1")?;
        a.wait_for("attach")?;
        a.press("attach")?;
        a.press("queue")?;
        a.on_pick_paths(paths.to_vec())?;
        a.press("add-file")?;
        a.wait_for("sample.gif")?;
        assert!(!a.shows("压缩 JPEG") && !a.shows("直接发送"));
        a.press("照片压缩")?;
        a.wait_for("直接发送")?;
        assert_eq!(
            a.screen().accessibility_state("label:照片压缩")?.pressed,
            Some(Checked::True)
        );
        assert_eq!(
            a.screen()
                .texts()
                .iter()
                .filter(|s| **s == "压缩 JPEG")
                .count(),
            1
        );
        a.press("send-queue")?;
        a.wait_for("GIF 请单独发送，音频请单独成组，或切换到“原文件”。")?;
        a.press("原文件")?;
        assert_eq!(
            a.screen().accessibility_state("label:照片压缩")?.pressed,
            Some(Checked::False)
        );
        assert!(!a.shows("压缩 JPEG") && !a.shows("直接发送"));
        a.press("dismiss")
    })
}

#[test]
fn completion_selection_tracks_the_keyboard_and_clicks() -> Result<(), String> {
    demo_at(960., 740., |a| {
        // Non-bot chat without commands must NOT pop up hardcoded fake `/` commands.
        a.press("chat-2")?;
        a.wait_for("composer")?;
        a.type_text("composer", "/")?;
        assert!(!a.shows("complete-0"));
        assert!(!a.shows("command-menu-btn"));

        // Inject real multi-bot group commands into chat-1 ("产品讨论", supergroup or basic group).
        a.press("chat-1")?;
        a.wait_for("composer")?;
        a.send_host_event(
            "fixture",
            json!({"@type":"updateNewChat","chat":{
                "id":1,
                "title":"产品讨论",
                "type":{"@type":"chatTypeSupergroup","supergroup_id":700,"is_channel":false},
                "positions":[{"list":{"@type":"chatListMain"},"order":100}]
            }}),
        )?;
        a.send_host_event(
            "fixture",
            json!({"@type":"updateUser","user":{
                "id":801,"first_name":"Helper","username":"helper_bot","type":{"@type":"userTypeBot"}
            }}),
        )?;
        a.send_host_event(
            "fixture",
            json!({"@type":"updateUser","user":{
                "id":802,"first_name":"Ops","username":"ops_bot","type":{"@type":"userTypeBot"}
            }}),
        )?;
        a.send_host_event(
            "fixture",
            json!({"@type":"updateSupergroupFullInfo","supergroup_id":700,"supergroup_full_info":{
                "bot_commands":[
                    {"bot_user_id":801,"commands":[
                        {"command":"start","description":"开始"},
                        {"command":"help","description":"帮助"},
                        {"command":"status","description":"查看状态"}
                    ]},
                    {"bot_user_id":802,"commands":[
                        {"command":"deploy","description":"发布版本"},
                        {"command":"logs","description":"查看日志"},
                        {"command":"stop","description":"停止"}
                    ]}
                ]
            }}),
        )?;
        // Dynamic [ / ] command menu button appears for chats with commands
        a.wait_for("command-menu-btn")?;
        a.press("command-menu-btn")?;
        a.wait_for("complete-0")?;
        a.wait_for("/start@helper_bot")?;
        a.press("cmd-fill-0")?;
        a.wait_for_gone("complete-0", Duration::from_secs(2))?;
        assert_eq!(
            a.screen().input_text("composer")?,
            Some("/start@helper_bot ")
        );

        // Typing `/` supports keyboard up/down + tab completion
        a.clear("composer")?;
        a.type_text("composer", "/")?;
        a.wait_for("complete-5")?;
        for _ in 0..5 {
            a.press_key("down")?;
        }
        assert!(a.screen().accessibility_state("complete-5")?.selected);
        a.press_key("tab")?;
        a.wait_for_gone("complete-5", Duration::from_secs(2))?;
        assert_eq!(a.screen().input_text("composer")?, Some("/stop@ops_bot "));

        // Emoji completion via click
        a.clear("composer")?;
        a.type_text("composer", ":th")?;
        a.wait_for(":thumbsup:")?;
        a.press("complete-0")?;
        a.wait_for_gone("complete-0", Duration::from_secs(2))?;
        assert_eq!(a.screen().input_text("composer")?, Some("👍"));

        // Mention without username inserts [name](tg://user?id=...)
        a.send_host_event(
            "fixture",
            json!({"@type":"updateUser","user":{
                "id":905,"first_name":"无名好友","last_name":"","type":{"@type":"userTypeRegular"}
            }}),
        )?;
        a.clear("composer")?;
        a.type_text("composer", "@无名")?;
        a.wait_for("complete-0")?;
        a.wait_for("按姓名提及")?;
        a.press("complete-0")?;
        a.wait_for_gone("complete-0", Duration::from_secs(2))?;
        assert_eq!(
            a.screen().input_text("composer")?,
            Some("[无名好友](tg://user?id=905) ")
        );
        Ok(())
    })
}

#[test]
fn failed_drafts_show_a_wrapping_summary_not_the_body() -> Result<(), String> {
    demo_at(320., 740., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        let title = "这是一个很长的测试会话名称用来确认窄窗口下仍能看到失败类型和字数";
        a.send_host_event(
            "fixture",
            json!({"@type":"updateNewChat","chat":{"id":22,"title":title}}),
        )?;
        a.send_host_event(
            "fixture",
            json!({"@type":"failedDraft","chat_id":22,"text":"not-a-preview"}),
        )?;
        a.wait_for("outbox-toggle")?;
        a.press("outbox-toggle")?;
        let summary = format!("{title} · 文字 13 字");
        a.wait_for(&summary)?;
        let bounds = a.screen().layout(&summary)?.unwrap().bounds;
        assert!(
            bounds.size.height > px(20.) && bounds.right() <= px(320.),
            "{bounds:?}"
        );
        assert!(
            !a.screen()
                .texts()
                .iter()
                .any(|s| s.contains("not-a-preview"))
        );
        a.press("outbox-discard-0")?;
        a.wait_for("outbox-confirm")?;
        a.press("取消")?;
        a.wait_for("outbox-review-0")
    })
}

#[test]
fn phase2_contacts_folder_editor_language_and_profile_work() -> Result<(), String> {
    demo_at(960., 740., |a| {
        // Open Contacts & New Group modal
        a.press("contacts-open")?;
        a.wait_for("contacts-panel")?;
        a.press("contacts-tab-create")?;
        a.wait_for("new-group-title")?;
        a.press("dismiss")?;

        // Open Folders -> Create Folder editor
        a.press("manage-folders")?;
        a.wait_for("folder-create-btn")?;
        a.press("folder-create-btn")?;
        a.wait_for("folder-editor")?;
        a.wait_for("folder-name-input")?;
        a.press("dismiss")?;

        // Open Settings -> Switch language -> English / Chinese
        a.press("settings-open")?;
        a.wait_for("lang-en")?;
        a.press("lang-en")?;
        a.wait_for("Interface Language")?;
        a.press("lang-zh")?;
        a.wait_for("界面语言")?;

        // Switch to Account -> Profile Editor
        a.press("account")?;
        a.wait_for("profile-editor")?;
        a.wait_for("profile-save-name")?;
        a.press("back-settings")
    })
}

#[test]
fn phase3_security_lock_multi_account_and_poll_creator_work() -> Result<(), String> {
    demo_at(960., 740., |a| {
        // 1. Settings -> Notifications & Privacy -> Privacy rules, Active sessions, Local Passcode Lock
        a.press("settings-open")?;
        a.wait_for("notifications")?;
        a.press("notifications")?;
        a.wait_for("privacy-rules")?;
        a.wait_for("active-sessions")?;
        a.wait_for("local-passcode-section")?;

        // Set passcode, lock app, verify lock screen, unlock with passcode
        a.type_text("passcode-new", "9876")?;
        a.press("passcode-save-btn")?;
        a.wait_for("lock-app-btn")?;
        a.press("lock-app-btn")?;
        a.wait_for("lock-screen")?;
        a.type_text("unlock-input", "9876")?;
        a.press("unlock-submit")?;
        a.wait_for_gone("lock-screen", Duration::from_secs(2))?;

        // 2. Settings -> Account -> Multi-account switcher
        a.press("settings-open")?;
        a.wait_for("account")?;
        a.press("account")?;
        a.wait_for("multi-account-card")?;
        a.type_text("add-account-input", "工作小号")?;
        a.press("add-account-btn")?;
        a.wait_for("工作小号")?;
        a.press("back-settings")?;

        // 3. Open chat-1 -> Create Poll modal from attach menu
        a.press("chat-1")?;
        a.wait_for("attach")?;
        a.press("attach")?;
        a.wait_for("attach-poll")?;
        a.press("attach-poll")?;
        a.wait_for("poll-creator")?;
        a.press("dismiss")
    })
}

#[test]
fn phase4_voice_gated_incoming_call_decline_stories_and_secret_chats_work() -> Result<(), String> {
    demo_at(960., 740., |a| {
        // 1. Select Private chat (chat-2) & verify unfinished mic/outgoing-call triggers are hidden
        a.press("chat-2")?;
        a.wait_for("composer")?;
        assert!(a.screen().layout("voice-record-btn")?.is_none());

        // 2. Open Chat Details -> verify outgoing call trigger is hidden, incoming call banner only offers decline
        a.press("details-open")?;
        a.wait_for("open-stories")?;
        assert!(a.screen().layout("start-voice-call")?.is_none());
        a.send_host_event(
            "fixture",
            json!({
                "@type": "updateCall",
                "call": {
                    "id": 77,
                    "user_id": 2,
                    "is_outgoing": false,
                    "is_video": false,
                    "state": {"@type": "callStatePending"}
                }
            }),
        )?;
        a.wait_for("call-banner")?;
        assert!(a.screen().layout("call-accept-btn")?.is_none());
        a.press("call-hangup-btn")?;
        a.wait_for_gone("call-banner", Duration::from_secs(2))?;

        // 3. Open Stories Viewer from Chat Details
        a.press("open-stories")?;
        a.wait_for("story-viewer")?;
        a.press("story-close")?;
        a.wait_for_gone("story-viewer", Duration::from_secs(2))?;
        a.press("back-details")?;

        // 4. Settings -> Notifications & Privacy -> Secret Chats switch
        a.press("settings-open")?;
        a.wait_for("notifications")?;
        a.press("notifications")?;
        a.wait_for("secret-chats-switch")?;
        a.press("secret-chats-switch")?;
        a.press("back-settings")
    })
}

#[test]
fn phase5_about_update_check_crash_export_and_push_bridge_work() -> Result<(), String> {
    demo_at(960., 740., |a| {
        // Open Settings -> About -> Check Updates & Export Redacted Crash Report
        a.press("settings-open")?;
        a.wait_for("about")?;
        a.press("about")?;
        a.wait_for("check-updates-btn")?;
        a.press("check-updates-btn")?;
        a.wait_for("update-status")?;
        assert!(
            a.screen()
                .texts()
                .iter()
                .any(|t| t.contains("已是最新版本")),
            "expected up-to-date status, got {:?}",
            a.screen().texts()
        );
        a.press("export-crash-btn")?;
        a.wait_for("crash-export-path")?;
        a.press("back-settings")?;

        // Mobile push bridge notification tap routes directly to target chat
        assert!(crate::push_bridge::deliver_notification_tap(2));
        a.wait_for("xiaolin_demo")
            .or_else(|_| a.wait_for("room-title"))
    })
}
