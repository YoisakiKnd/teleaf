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
    demo_at(360., 740., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        a.type_text("composer", "/")?;
        a.wait_for("complete-0")?;
        a.wait_for("/start")?;
        a.wait_for("开始")?;
        for _ in 0..5 {
            a.press_key("down")?;
        }
        a.wait_for("complete-5")?;
        assert!(a.screen().accessibility_state("complete-5")?.selected);
        a.press_key("tab")?;
        a.wait_for_gone("complete-5", Duration::from_secs(2))?;
        assert_eq!(a.screen().input_text("composer")?, Some("/stop "));
        a.clear("composer")?;
        a.type_text("composer", ":th")?;
        a.wait_for(":thumbsup:")?;
        a.press("complete-0")?;
        a.wait_for_gone("complete-0", Duration::from_secs(2))?;
        assert_eq!(a.screen().input_text("composer")?, Some("👍"));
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
