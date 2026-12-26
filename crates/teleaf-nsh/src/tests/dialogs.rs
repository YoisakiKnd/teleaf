use super::*;
use nsh_core::Checked;
use serde_json::{Value, json};
use teleaf_core::{Action, Command};

fn open_poll(app: &mut Headless, poll: Value, outgoing: bool) -> Result<(), String> {
    app.press("chat-1")?;
    app.wait_for("message-5")?;
    app.send_host_event(
        "fixture",
        json!({"@type":"updateNewMessage", "message":{
            "chat_id":1, "id":110, "is_outgoing":outgoing,
            "content":{"@type":"messagePoll", "poll":poll}
        }}),
    )?;
    app.wait_for("poll-110")?;
    app.press("投票详情")?;
    app.wait_for("choice-0")?;
    assert!(!app.screen().texts().iter().any(|s| s.contains("[●]")
        || s.contains("[○]")
        || s.contains("取消 / 返回")
        || s.contains("[###")));
    Ok(())
}

#[test]
fn poll_draft_and_results_are_distinct_and_stop_needs_confirmation() -> Result<(), String> {
    demo(1024., |app| {
        open_poll(
            app,
            json!({"id":"72", "question":"选出两个时间段", "total_voter_count":5,
                "type":{"@type":"pollTypeRegular","allow_multiple_answers":true},
                "options":[{"text":"周一", "is_chosen":true,"voter_count":3,"vote_percentage":60}, {"text":"周五"}]
            }),
            true,
        )?;
        app.wait_for("已投")?;
        app.wait_for("3 票")?;
        app.wait_for("60%")?;
        assert_eq!(
            app.screen().accessibility_state("choice-0")?.checked,
            Some(Checked::True)
        );
        app.press("choice-0")?;
        assert_eq!(
            app.screen().accessibility_state("choice-0")?.checked,
            Some(Checked::False)
        );
        assert!(!app.screen().enabled("choice-2")?);
        app.press("choice-1")?;
        app.wait_for("已投")?;
        assert_eq!(
            app.screen().accessibility_state("choice-1")?.checked,
            Some(Checked::True)
        );
        assert!(app.screen().enabled("choice-2")?);
        app.wait_for("更新选择")?;
        app.wait_for("撤回投票")?;
        app.press("choice-4")?;
        app.wait_for("poll-confirm-stop")?;
        app.press("继续投票")?;
        app.wait_for("choice-4")?;
        app.press("choice-5")?;
        app.wait_for_gone("choice", Duration::from_secs(2))?;
        app.press("投票详情")?;
        app.wait_for("choice-0")?;
        assert_eq!(
            app.screen().accessibility_state("choice-0")?.checked,
            Some(Checked::True)
        );
        app.press("choice-3")?;
        app.wait_for_gone("choice", Duration::from_secs(2))
    })
}

#[test]
fn vote_submit_and_changed_poll_do_not_reuse_an_old_index() -> Result<(), String> {
    demo_at(390., 730., |app| {
        open_poll(
            app,
            json!({"id":"72", "question":"多选", "type":{"allow_multiple_answers":true},
                "options":[{"text":"提交选择"},{"text":"结束投票"}]
            }),
            false,
        )?;
        assert!(!app.screen().enabled("choice-2")?);
        assert!(app.screen().layout("choice-4")?.is_none());
        app.press("choice-1")?;
        app.press("choice-0")?;
        for id in ["choice-0", "choice-1"] {
            assert_eq!(
                app.screen().accessibility_state(id)?.checked,
                Some(Checked::True)
            );
        }
        app.press("choice-2")?;
        app.wait_for_gone("choice", Duration::from_secs(2))?;
        app.press("投票详情")?;
        app.wait_for("choice-2")?;
        app.send_host_event("fixture", json!({"@type":"updateMessageContent", "chat_id":1,"message_id":110,
            "new_content":{"@type":"messagePoll","poll":{"id":"73", "question":"替换投票", "options":[{"text":"另一个"}]}}}))?;
        app.wait_for("这条投票已不可用")?;
        assert!(app.screen().layout("choice-1")?.is_none());
        app.press("choice-0")?;
        app.wait_for_gone("choice", Duration::from_secs(2))
    })
}

#[test]
fn single_vote_and_live_closure_invalidate_the_pending_stop() -> Result<(), String> {
    demo(1024., |app| {
        let mut poll = json!({"id":"71", "question":"单选", "type":{"@type":"pollTypeRegular"},
            "options":[{"text":"上午"},{"text":"下午"}]
        });
        open_poll(app, poll.clone(), true)?;
        assert_eq!(
            app.screen().accessibility(Some("choice-1"))?.unwrap().role,
            Some(AccessibilityRole::Radio)
        );
        app.press("choice-1")?;
        app.wait_for_gone("choice", Duration::from_secs(2))?;
        app.press("投票详情")?;
        app.wait_for("结束投票")?;
        app.press("choice-2")?;
        app.wait_for("poll-confirm-stop")?;
        for update in [
            json!({"@type":"updateNewMessage","message":{"chat_id":1,"id":111,
                "content":{"@type":"messageText","text":{"text":"另一条消息"}}}}),
            json!({"@type":"updateFile","file":{"id":99002,
                "local":{"is_downloading_active":true,"downloaded_size":24}}}),
        ] {
            let kind = update["@type"].as_str().unwrap().to_owned();
            app.send_host_event("fixture", update)?;
            app.settle();
            assert!(
                app.screen().layout("poll-confirm-stop")?.is_some(),
                "stop confirmation lost on {kind}"
            );
        }
        poll["is_closed"] = json!(true);
        app.send_host_event(
            "fixture",
            json!({"@type":"updateMessageContent", "chat_id":1,"message_id":110,
            "new_content":{"@type":"messagePoll","poll":poll}}),
        )?;
        app.wait_for_gone("poll-confirm-stop", Duration::from_secs(2))?;
        assert!(!app.screen().enabled("choice-1")?);
        assert!(app.screen().layout("choice-3")?.is_none());
        app.press("choice-2")?;
        app.wait_for_gone("choice", Duration::from_secs(2))
    })
}

#[test]
fn pending_stop_cannot_return_after_permission_target_or_dialog_changes() -> Result<(), String> {
    demo(1024., |app| {
        let poll = |id| {
            json!({"id":id,"question":"单选","type":{"@type":"pollTypeRegular"},
            "options":[{"text":"上午"},{"text":"下午"}]})
        };
        open_poll(app, poll(71), true)?;
        let replace = |app: &mut Headless, id, outgoing, closed| {
            let mut data = poll(id);
            data["is_closed"] = json!(closed);
            let message = json!({
                "chat_id":1, "id":110, "is_outgoing":outgoing,
                "content":{"@type":"messagePoll","poll":data}
            });
            app.send_host_event(
                "fixture",
                json!({"@type":"updateNewMessage","message":message}),
            )
        };
        // Demo edit permission follows outgoing. Restore each condition
        // separately, including a new poll under the same message ID.
        for (id, outgoing, closed) in [(71, false, false), (72, true, false), (71, true, true)] {
            app.press("choice-2")?;
            app.wait_for("poll-confirm-stop")?;
            replace(app, id, outgoing, closed)?;
            app.wait_for_gone("poll-confirm-stop", Duration::from_secs(2))?;
            assert!(!app.shows("结束投票"));
            replace(app, 71, true, false)?;
            app.wait_for("结束投票")?;
            assert!(app.screen().layout("poll-confirm-stop")?.is_none());
        }
        app.press("choice-2")?;
        app.wait_for("poll-confirm-stop")?;
        app.press_key("escape")?;
        app.wait_for_gone("choice", Duration::from_secs(2))?;
        app.press("投票详情")?;
        app.wait_for("结束投票")?;
        assert!(app.screen().layout("poll-confirm-stop")?.is_none());
        app.press("choice-2")?;
        app.wait_for("poll-confirm-stop")?;
        app.press("poll-confirm-stop")?;
        app.wait_for_gone("choice", Duration::from_secs(2))
    })
}

#[test]
fn multi_choice_keeps_long_poll_scrolled_to_the_edited_option() -> Result<(), String> {
    demo(1100., |app| {
        let options: Vec<_> = (0..16)
            .map(|i| json!({"text":format!("选项 {i}")}))
            .collect();
        open_poll(
            app,
            json!({"id":"80", "question":"多选", "type":{"allow_multiple_answers":true}, "options":options}),
            false,
        )?;
        app.scroll("choice", px(1200.))?;
        app.wait_for("choice-15")?;
        let last = app.screen().layout("choice-15")?.unwrap();
        assert!(!last.clipped);
        app.press("choice-15")?;
        assert_eq!(
            app.screen().layout("choice-15")?.unwrap().bounds,
            last.bounds
        );
        assert_eq!(
            app.screen().accessibility_state("choice-15")?.checked,
            Some(Checked::True)
        );
        app.press("choice-16")?;
        app.wait_for_gone("choice", Duration::from_secs(2))
    })
}

#[test]
fn answered_quiz_and_closed_poll_only_show_results() -> Result<(), String> {
    for (closed, voted) in [(false, true), (true, false)] {
        demo(900., |app| {
            open_poll(
                app,
                json!({"id":"12", "question":"测验", "is_closed":closed,
                    "type":{"@type":"pollTypeQuiz", "correct_option_id":1, "explanation":"解析文字"},
                    "options":[{"text":"选项甲", "is_chosen":voted}, {"text":"选项乙"}]
                }),
                false,
            )?;
            app.wait_for("正确答案")?;
            app.wait_for("解析文字")?;
            assert!(!app.screen().enabled("choice-0")?);
            assert!(!app.screen().enabled("choice-1")?);
            assert!(app.screen().layout("choice-3")?.is_none());
            app.press_key("escape")?;
            app.wait_for_gone("choice", Duration::from_secs(2))
        })?;
    }
    Ok(())
}

#[test]
fn link_picker_wraps_the_full_target_and_dispatches_the_tag() -> Result<(), String> {
    demo(900., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        let url = format!("https://example.invalid/{}end", "section/".repeat(24));
        app.send_host_event("fixture", json!({"@type":"updateNewMessage", "message":{
            "chat_id":1,"id":110,"content":{"@type":"messageText", "text":{"text":"详情 #topic", "entities":[
                {"offset":0,"length":2,"type":{"@type":"textEntityTypeTextUrl","url":url}},
                {"offset":3,"length":6,"type":{"@type":"textEntityTypeHashtag"}}
            ]}}
        }}))?;
        app.wait_for("bubble-110")?;
        app.right_click("bubble-110")?;
        app.wait_for("menu-OpenMessageLink")?;
        app.press("menu-OpenMessageLink")?;
        app.wait_for("link-1")?;
        assert!(app.shows(&url));
        let height = |id| app.screen().layout(id).unwrap().unwrap().bounds.size.height;
        assert!(height("link-0") > height("link-1"));
        app.press("link-1")?;
        app.wait_for_gone("links", Duration::from_secs(2))?;
        app.wait_for("search")
    })
}

#[test]
fn inline_keyboard_keeps_row_and_column_and_hides_private_payloads() -> Result<(), String> {
    demo(1100., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.send_host_event("fixture", json!({"@type":"updateNewMessage", "message":{
            "chat_id":1, "id":110,"content":{"@type":"messageText", "text":{"text":"机器人"}},
            "reply_markup":{"@type":"replyMarkupInlineKeyboard", "rows":[
                [{"text":"未知", "type":{"@type":"inlineKeyboardButtonTypeUnsupported"}}],
                [{"text":"登录", "type":{"@type":"inlineKeyboardButtonTypeLoginUrl", "url":"http://example.invalid/token"}},
                 {"text":"确认", "type":{"@type":"inlineKeyboardButtonTypeCallback", "data":"YWNr"}}]
            ]}
        }}))?;
        app.wait_for("bubble-110")?;
        app.right_click("bubble-110")?;
        app.wait_for("menu-InlineButtons")?;
        app.press("menu-InlineButtons")?;
        app.wait_for("inline-1-1")?;
        assert!(!app.screen().enabled("inline-0-0")?);
        assert!(!app.screen().enabled("inline-1-0")?);
        assert!(!app.shows("YWNr") && !app.shows("http://example.invalid/token"));
        let pos = |id| app.screen().layout(id).unwrap().unwrap().bounds.origin;
        assert!(pos("inline-0-0").y < pos("inline-1-0").y);
        assert!(pos("inline-1-0").x < pos("inline-1-1").x);
        app.press("inline-1-1")?;
        app.wait_for_gone("inline-picker", Duration::from_secs(2))?;
        app.wait_for("离线演示：已触发回调")
    })
}

// The profile and settings panes have their own confirmations. Exercise the
// core choice route directly without depending on those separate controls.
#[component]
fn PromptRoot() -> impl IntoElement {
    let b = bridge::CoreBridge::start(true, None).unwrap();
    on_host_event("fixture", move |value| {
        b.dispatch(Command::DemoFixture(value.clone()))
    });
    on_host_event("preview-pack", move |value| {
        b.dispatch(Command::SelectMessage(value.as_i64()));
        b.action(Action::StickerPack);
    });
    on_host_event("prompt", move |value| match value.as_str().unwrap() {
        "block" => b.action(Action::Block),
        "logout" => b.action(Action::Logout),
        "mute" => b.action(Action::MuteDuration),
        "join" => b.action(Action::Join),
        "leave" => b.action(Action::Leave),
        _ => unreachable!(),
    });
    session(b)
}

#[test]
fn asynchronous_pack_replaces_another_choice_but_file_updates_keep_the_grid() -> Result<(), String>
{
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<PromptRoot>());
    cfg.viewport = Size::new(px(980.), px(820.));
    cfg.content_culling = true;
    cfg.environment.os = nsh_core::platform::Os::MacOs;
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for_within("chat-1", Duration::from_secs(12))?;
    app.press("chat-1")?;
    app.wait_for("message-5")?;
    for (id, set) in [(741, "490"), (742, "491")] {
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewMessage", "message":{
                "chat_id":1, "id":id, "content":{"@type":"messageSticker", "sticker":{
                    "set_id":set, "width":256, "height":256, "emoji":"😊", "sticker":{"id":id+100},
                    "format":{"@type":"stickerFormatWebp"}
                }}
            }}),
        )?;
    }
    app.send_host_event("prompt", json!("mute"))?;
    app.wait_for("choice-0")?;
    app.send_host_event("preview-pack", json!(741))?;
    app.wait_for("pack-pixels-100")?;
    assert!(app.screen().layout("choice-0")?.is_none());
    assert!(!app.shows("通知设置"));
    let first = app.screen().id("pack-grid")?;
    app.press("pack-sticker-0")?;
    app.wait_for("pack-expanded")?;
    app.send_host_event(
        "fixture",
        json!({"@type":"updateFile", "file":{"id":99001,
        "local":{"is_downloading_active":true, "downloaded_size":20}}}),
    )?;
    app.settle();
    assert_eq!(app.screen().id("pack-grid")?, first);
    app.wait_for("pack-expanded")?;
    // The demo returns the same title, thumbnails and installed state for
    // both sets. The replacement must not inherit the first set's zoom.
    for _ in 0..2 {
        let old_grid = app.screen().id("pack-grid")?;
        app.send_host_event("preview-pack", json!(742))?;
        app.wait_for("pack-toggle")?;
        app.wait_for("pack-pixels-100")?;
        assert_ne!(app.screen().id("pack-grid")?, old_grid);
        assert!(app.screen().layout("pack-expanded")?.is_none());
        app.press("pack-sticker-0")?;
        app.wait_for("pack-expanded")?;
    }
    app.press("pack-back")?;
    app.wait_for("pack-toggle")?;
    app.send_host_event("prompt", json!("logout"))?;
    app.wait_for("确认退出登录？")?;
    assert!(app.screen().layout("pack-toggle")?.is_none());
    app.press("choice-1")?;
    app.wait_for_gone("choice", Duration::from_secs(2))
}

#[test]
fn confirmation_rechecks_the_target_and_cancels_without_dispatching() -> Result<(), String> {
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<PromptRoot>());
    cfg.viewport = Size::new(px(390.), px(740.));
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for_within("chat-2", Duration::from_secs(12))?;
    app.press("chat-2")?;
    app.wait_for("message-1")?;
    app.send_host_event("prompt", json!("block"))?;
    app.wait_for("屏蔽用户")?;
    assert!(app.screen().enabled("choice-0")?);
    app.send_host_event(
        "fixture",
        json!({"@type":"updateNewChat", "chat":{
            "id":2, "title":"小林", "type":{"@type":"chatTypePrivate", "user_id":101},
            "block_list":{"@type":"blockListMain"}
        }}),
    )?;
    app.wait_for("此操作已不可用，请取消后重试。")?;
    assert!(!app.screen().enabled("choice-0")?);
    app.press("choice-1")?;
    app.wait_for_gone("choice", Duration::from_secs(2))?;
    app.send_host_event("prompt", json!("block"))?;
    app.wait_for("取消屏蔽")?;
    app.wait_for("用户隐私")?;
    app.send_host_event("prompt", json!("logout"))?;
    app.wait_for("确认退出登录？")?;
    assert!(!app.shows("用户隐私"));
    app.press_key("escape")?;
    app.wait_for_gone("choice", Duration::from_secs(2))?;
    app.send_host_event("prompt", json!("mute"))?;
    app.wait_for("8 小时")?;
    app.wait_for("取消静音")?;
    app.press("choice-5")?;
    app.wait_for_gone("choice", Duration::from_secs(2))?;
    app.send_host_event("fixture", json!({"@type":"updateNewChat", "chat":{
        "id":2, "title":"新频道", "type":{"@type":"chatTypeSupergroup", "supergroup_id":8, "is_channel":true}
    }}))?;
    for (action, label) in [("join", "订阅频道"), ("leave", "取消订阅")] {
        app.send_host_event("prompt", json!(action))?;
        app.wait_for(label)?;
        app.press("choice-1")?;
        app.wait_for_gone("choice", Duration::from_secs(2))?;
    }
    Ok(())
}
