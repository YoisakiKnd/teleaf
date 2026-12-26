use super::*;
use nsh_core::Checked;

fn selected_message(app: &mut Headless) -> Result<(), String> {
    app.press("chat-1")?;
    app.wait_for("bubble-5")?;
    app.press("multi")?;
    app.wait_for("select-5")?;
    app.press("select-5")?;
    app.wait_for("已选 1")
}

#[test]
fn space_in_selection_never_reveals_the_focused_spoiler() -> Result<(), String> {
    demo(1100., |app| {
        app.press("chat-1")?;
        app.wait_for("bubble-5")?;
        app.send_host_event("fixture", serde_json::json!({
            "@type":"updateNewMessage", "message":{"id":106, "chat_id":1,
                "content":{"@type":"messageText", "text":teleaf_core::markdown::formatted_text("||多选时不可见||")}}
        }))?;
        app.wait_for("bubble-106")?;
        app.press_key("escape")?;
        assert!(snapshot(app)?.contains("selected=None"));
        app.press("multi")?;
        app.wait_for("已选 0")?;
        app.press_key("space")?;
        assert!(snapshot(app)?.contains("selected=None multi=0"));
        app.press_key("escape")?;
        app.wait_for_gone("batch", Duration::from_secs(2))?;
        app.right_click("bubble-106")?;
        app.wait_for("menu-ToggleMultiSelect")?;
        app.press("menu-ToggleMultiSelect")?;
        app.wait_for("已选 1")?;
        for count in [0, 1] {
            app.press_key("space")?;
            app.wait_for(&format!("已选 {count}"))?;
            assert!(snapshot(app)?.contains(&format!("selected=Some(106) multi={count}")));
            assert!(!app.shows("多选时不可见"));
        }
        app.press("batch-forward")?;
        app.wait_for("forward-query")?;
        app.press_key("space")?;
        assert!(snapshot(app)?.contains("selected=Some(106) multi=1"));
        app.press("取消")?;
        app.wait_for_gone("forward", Duration::from_secs(2))?;
        app.press_key("escape")?;
        app.wait_for_gone("batch", Duration::from_secs(2))?;
        assert!(!app.shows("多选时不可见"));
        app.press_key("space")?;
        app.wait_for("多选时不可见")
    })
}

#[test]
fn forwarding_selects_before_sending_and_preserves_option_dependencies() -> Result<(), String> {
    demo(1100., |app| {
        selected_message(app)?;
        app.press("batch-forward")?;
        app.wait_for("全部可转发")?;
        app.press("移除说明")?;
        app.settle();
        for id in ["forward-copy", "forward-strip"] {
            assert_eq!(
                app.screen().accessibility_state(id)?.checked,
                Some(Checked::True)
            );
        }
        app.press("作为副本")?;
        app.settle();
        for id in ["forward-copy", "forward-strip"] {
            assert_eq!(
                app.screen().accessibility_state(id)?.checked,
                Some(Checked::False)
            );
        }
        app.type_text("forward-query", "@xiaolin")?;
        app.wait_for("target-2")?;
        app.wait_for("@xiaolin_demo")?;
        assert!(!app.shows("forward-confirm"));
        app.press_key("enter")?;
        app.wait_for("recipient-2")?;
        assert!(app.screen().selected("target-2")?);
        app.type_text("forward-query", "xyz")?;
        app.wait_for("没有匹配的会话")?;
        app.press_key("enter")?;
        app.settle();
        assert!(!app.shows("forward-confirm") && !app.shows("forward-open"));
        app.press("取消")?;
        app.wait_for("已选 1")
    })
}

#[test]
fn touch_forwarding_keeps_long_recipients_and_actions_above_the_keyboard() -> Result<(), String> {
    demo_at(390., 844., |app| {
        let title = "同名转发目标".repeat(20);
        for id in [301, 302] {
            app.send_host_event(
                "fixture",
                serde_json::json!({
                    "@type":"updateNewChat", "chat":{"id":id, "title": title,
                    "positions":[{"list":{"@type":"chatListMain"},"order":"1"}]}
                }),
            )?;
        }
        app.press("chat-1")?;
        app.wait_for("bubble-5")?;
        app.press("bubble-5")?;
        app.wait_for("menu-Forward")?;
        app.press("menu-Forward")?;
        app.wait_for("forward-query")?;
        app.set_environment("IME", |e| e.keyboard_height = px(310.))?;
        app.type_text("forward-query", "同名")?;
        app.wait_for("会话 ID：301")?;
        app.wait_for("会话 ID：302")?;
        app.press("target-302")?;
        app.wait_for("recipient-302")?;
        for id in ["recipient-302", "forward-open", "forward-confirm"] {
            let layout = app.screen().layout(id)?.unwrap();
            let bounds = layout.bounds;
            assert!(
                !layout.hidden
                    && !layout.clipped
                    && bounds.origin.y.0 + bounds.size.height.0 <= 534.,
                "{id}: {layout:?}"
            );
        }
        app.press("forward-confirm")?;
        app.wait_for_gone("forward", Duration::from_secs(2))
    })
}

#[test]
fn batch_revoke_switch_changes_scope_without_confirming() -> Result<(), String> {
    demo(1100., |app| {
        selected_message(app)?;
        app.press("batch-delete")?;
        app.wait_for("revoke")?;
        assert_eq!(
            app.screen().accessibility_state("revoke")?.checked,
            Some(Checked::True)
        );
        app.press("为所有人删除")?;
        app.settle();
        assert_eq!(
            app.screen().accessibility_state("revoke")?.checked,
            Some(Checked::False)
        );
        app.press("取消")?;
        app.wait_for("已选 1")?;
        app.wait_for("message-5")
    })
}

#[test]
fn topics_keep_titles_separate_and_show_the_current_selection() -> Result<(), String> {
    demo_at(390., 844., |app| {
        app.press("chat-3")?;
        app.wait_for("话题")?;
        app.press("话题")?;
        app.wait_for("topic-11")?;
        app.wait_for("设计评审")?;
        assert!(!app.screen().selected("topic-11")?);
        app.press("topic-11")?;
        app.wait_for("active-topic-11")?;
        app.press("话题")?;
        app.wait_for("topic-11")?;
        assert!(app.screen().selected("topic-11")?);
        assert!(!app.screen().selected("topic-12")?);
        app.press("dismiss")?;
        app.wait_for("topic-shortcut-12")?;
        app.press("topic-shortcut-12")?;
        app.wait_for("active-topic-12")?;
        app.press("退出话题")?;
        app.wait_for("message-5")
    })
}

#[test]
fn closed_topic_and_unread_badge_survive_a_long_title() -> Result<(), String> {
    demo_at(390., 844., |app| {
        app.press("chat-3")?;
        app.wait_for("话题")?;
        app.press("话题")?;
        app.wait_for("topic-11")?;
        let title = "[评审] 长话题名称".repeat(6);
        app.send_host_event(
            "fixture",
            serde_json::json!({
                "@type":"updateNewChat", "chat":{"id":3,"title":"设计讨论","is_forum":true,
                   "topics":[{"info":{"forum_topic_id":13,"name":title,"is_closed":true},
                                "unread_count":36,"is_pinned":true}]}
            }),
        )?;
        app.wait_for("topic-13")?;
        for label in [&*title, "已关闭", "36"] {
            let layout = app
                .screen()
                .layout(&format!("id:topic-13 >> {label}"))?
                .unwrap();
            assert!(!layout.hidden && !layout.clipped, "{label}: {layout:?}");
        }
        Ok(())
    })
}

#[test]
fn switcher_chat_identity_and_global_message_are_distinct() -> Result<(), String> {
    demo(1100., |app| {
        app.press("quick")?;
        app.wait_for("quick-0")?;
        assert!(app.screen().selected("quick-0")?);
        app.type_text("quick-query", "@xiaolin")?;
        app.wait_for("@xiaolin_demo")?;
        assert!(app.screen().selected("quick-2")?);
        assert!(
            !app.screen()
                .texts()
                .iter()
                .any(|t| t.starts_with("@xiaolin_demo ·"))
        );
        app.press_key("escape")?;
        app.wait_for("quick")?;
        app.press("quick")?;
        app.wait_for("quick-query")?;
        app.press_key("tab")?;
        app.type_text("quick-query", "cargo test")?;
        app.wait_for("hit-2-1")?;
        assert!(app.screen().selected("hit-2-1")?);
        let hit = app.screen().accessibility(Some("hit-2-1"))?.unwrap();
        assert!(hit.name.contains("cargo test"));
        assert!(!hit.name.contains("2023/") && !hit.name.contains("剧透内容"));
        app.press_key("enter")?;
        app.wait_for("comments-1")?;
        assert!(snapshot(app)?.contains("selected=Some(1)"));
        Ok(())
    })
}
