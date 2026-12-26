use super::*;
use nsh_core::Checked;
use serde_json::json;

fn send_poll(app: &mut Headless, id: i64, poll: serde_json::Value) -> Result<(), String> {
    app.send_host_event(
        "fixture",
        json!({
            "@type":"updateNewMessage", "message": {
                "id":id,"chat_id":1,"content":{"@type":"messagePoll", "poll":poll}
            }
        }),
    )?;
    app.wait_for(&format!("poll-{id}"))
}

fn picker_poll(app: &mut Headless, tab: &str) -> Result<(), String> {
    app.press("chat-1")?;
    app.wait_for("message-5")?;
    send_poll(
        app,
        716,
        json!({
            "id":"7160", "question":"Pick a day", "type":{"@type":"pollTypeRegular","allow_multiple_answers":true},
            "options":[{"text":"Monday"},{"text":"Friday"}]
        }),
    )?;
    app.press("emoji")?;
    app.wait_for("picker")?;
    app.press(&format!("id:picker >> {tab}"))?;
    app.wait_for("stickers")?;
    assert!(snapshot(app)?.contains("overlay=Some(Stickers)"));
    Ok(())
}

#[test]
fn docked_picker_keeps_timeline_poll_interactive() -> Result<(), String> {
    for tab in ["贴纸", "GIF"] {
        demo(1150., |app| {
            picker_poll(app, tab)?;
            assert!(!app.shows("picker-backdrop"));
            let screen = app.screen();
            assert!(
                screen.layout("timeline")?.unwrap().bounds.right()
                    <= screen.layout("picker")?.unwrap().bounds.origin.x
            );
            app.press("vote-716-1")?;
            app.settle();
            assert_checked(app, "vote-716-1", Checked::True)?;
            // The offline demo acknowledges setPollAnswer but does not simulate a
            // server poll update. VotePoll invalidates the timeline on dispatch.
            let timeline = |snapshot: &str| {
                snapshot
                    .split_whitespace()
                    .find_map(|s| s.strip_prefix("timeline="))
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
            };
            let before = timeline(&snapshot(app)?);
            app.press("提交选择")?;
            let after = snapshot(app)?;
            assert!(timeline(&after) > before, "{tab}: {after}");
            assert!(after.contains("overlay=Some(Stickers)"));
            app.press("投票详情")?;
            app.wait_for("choice-0")?;
            let state = snapshot(app)?;
            assert!(state.contains("selected=Some(716)"));
            assert!(state.contains("history=6 "), "unexpected message: {state}");
            assert!(!app.shows("message-101"));
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn picker_backdrop_blocks_poll_even_on_a_wide_screen() -> Result<(), String> {
    demo(1150., |app| {
        picker_poll(app, "贴纸")?;
        let blocked = |app: &mut Headless| -> Result<(), String> {
            app.wait_for("picker-backdrop")?;
            // Target the covered row directly, bypassing pointer hit testing as
            // a queued keyboard activation would. Neither action may escape.
            app.press_at("vote-716-0", Point::new(px(5.), px(5.)))?;
            app.press_at("投票详情", Point::new(px(5.), px(5.)))?;
            app.settle();
            assert_checked(app, "vote-716-0", Checked::False)?;
            assert!(snapshot(app)?.contains("overlay=Some(Stickers)"));
            assert!(!app.shows("choice-0"));
            Ok(())
        };
        app.press("picker-layout")?;
        blocked(app)?;
        app.press("picker-layout")?;
        app.wait_for_gone("picker-backdrop", Duration::from_secs(2))?;
        app.press("details-open")?;
        app.wait_for("details")?;
        blocked(app)?;
        app.press("details-open")?;
        app.wait_for_gone("picker-backdrop", Duration::from_secs(2))?;
        app.set_viewport(Size::new(px(931.), px(1050.)))?;
        blocked(app)?;
        app.set_viewport(Size::new(px(1150.), px(1050.)))?;
        app.wait_for_gone("picker-backdrop", Duration::from_secs(2))?;
        app.press("vote-716-0")?;
        app.settle();
        assert_checked(app, "vote-716-0", Checked::True)
    })
}

#[test]
fn poll_rechecks_the_message_and_blocks_menu_and_batch_actions() -> Result<(), String> {
    demo(1150., |app| {
        picker_poll(app, "GIF")?;
        app.press("vote-716-0")?;
        app.settle();
        assert_checked(app, "vote-716-0", Checked::True)?;
        app.send_host_event(
            "fixture",
            json!({"@type":"updateMessageContent", "chat_id":1,"message_id":716,
                "new_content":{"@type":"messagePoll","poll":{
                    "id":"7161","question":"Changed poll", "type":{"allow_multiple_answers":true},
                    "options":[{"text":"Friday"},{"text":"Monday"}]
                }}
            }),
        )?;
        app.wait_for("Changed poll")?;
        assert_checked(app, "vote-716-0", Checked::False)?;
        assert!(!app.screen().enabled("提交选择")?);
        app.press("close-picker")?;
        app.wait_for_gone("picker", Duration::from_secs(2))?;
        app.right_click("bubble-716")?;
        app.wait_for("menu-Reply")?;
        app.press_at("vote-716-0", Point::new(px(5.), px(5.)))?;
        app.settle();
        assert_checked(app, "vote-716-0", Checked::False)?;
        app.press("menu-ToggleMultiSelect")?;
        app.wait_for("select-716")?;
        assert!(app.screen().accessibility_state("vote-716-0")?.disabled);
        assert!(!app.shows("提交选择"));
        assert!(!app.screen().enabled("投票详情")?);
        assert!(snapshot(app)?.contains("history=6 "));
        Ok(())
    })
}

#[test]
fn multi_choice_preserves_labels_and_updates_check_state() -> Result<(), String> {
    demo(980., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        send_poll(
            app,
            710,
            json!({
                "id":"50", "question":"Pick two", "type":{"@type":"pollTypeRegular","allow_multiple_answers":true},
                "options":[{"text":"First"},{"text":"Second"}]
            }),
        )?;
        let option = app.screen().accessibility(Some("vote-710-1"))?.unwrap();
        assert_eq!(option.role, Some(AccessibilityRole::Checkbox));
        assert_eq!(option.checked, Some(Checked::False));
        assert_eq!(option.name, "Second");
        assert!(!app.shows("0 票 · 0%"));
        app.long_press("vote-710-1")?;
        app.wait_for("menu-Reply")?;
        app.press_key("escape")?;
        app.wait_for_gone("message-menu", Duration::from_secs(2))?;
        assert_eq!(
            app.screen().accessibility_state("vote-710-1")?.checked,
            Some(Checked::False)
        );
        app.press("vote-710-1")?;
        app.settle();
        let option = app.screen().accessibility(Some("vote-710-1"))?.unwrap();
        assert_eq!(option.checked, Some(Checked::True));
        assert_eq!(option.name, "Second");
        app.press("vote-710-0")?;
        app.press("提交选择")?;
        app.send_host_event(
            "fixture",
            json!({
                "@type":"updateMessageContent", "chat_id":1,"message_id":710,
                "new_content":{"@type":"messagePoll","poll":{
                    "id":"50","is_closed":true,"question":"Pick two",
                    "type":{"@type":"pollTypeRegular","allow_multiple_answers":true},
                    "options":[{"text":"First"},{"text":"Second","is_chosen":true}]
                }}
            }),
        )?;
        app.wait_for_gone("提交选择", Duration::from_secs(2))?;
        let closed = app.screen().accessibility_state("vote-710-0")?;
        assert!(closed.disabled);
        assert_eq!(closed.checked, Some(Checked::False));
        assert!(!app.shows("更新选择"));
        app.long_press("poll-710")?;
        app.wait_for("menu-Reply")
    })
}

#[test]
fn quiz_feedback_belongs_to_its_answer_and_never_precedes_the_vote() -> Result<(), String> {
    demo(980., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        let quiz = |id, voted| {
            json!({
                "id":id, "question":"Tea?", "total_voter_count":4,
                "type":{"@type":"pollTypeQuiz","correct_option_id":1,"explanation":"Quiz feedback"},
                "options":[{"text":"No","is_chosen":voted,"voter_count":1,"vote_percentage":25},
                           {"text":"Yes","voter_count":3,"vote_percentage":75}]
            })
        };
        send_poll(app, 711, quiz(51, false))?;
        let answer = app.screen().accessibility(Some("vote-711-1"))?.unwrap();
        assert_eq!(answer.role, Some(AccessibilityRole::Radio));
        assert!(!answer.disabled);
        for hidden in ["正确答案", "回答错误", "Quiz feedback", "3 票 · 75%"] {
            assert!(!app.shows(hidden));
        }
        send_poll(app, 712, quiz(52, true))?;
        app.wait_for("Quiz feedback")?;
        app.wait_for("id:vote-712-1 >> 正确答案")?;
        app.wait_for("id:vote-712-1 >> 3 票 · 75%")?;
        app.wait_for("id:vote-712-0 >> 回答错误")?;
        let chosen = app.screen().accessibility_state("vote-712-0")?;
        assert!(chosen.disabled);
        assert_eq!(chosen.checked, Some(Checked::True));
        assert_eq!(
            app.screen().accessibility_state("vote-712-1")?.checked,
            Some(Checked::False)
        );
        Ok(())
    })
}

#[test]
fn narrow_bot_buttons_wrap_without_exposing_payloads_or_bypassing_copy_protection()
-> Result<(), String> {
    demo_at(390., 844., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        let title = "复制整条消息中的完整活动说明";
        app.send_host_event("fixture", json!({"@type":"updateNewMessage","message":{
            "id":713,"chat_id":1,"can_be_saved":false,
            "content":{"@type":"messageText","text":{"text":"Bot"}},
            "reply_markup":{"@type":"replyMarkupInlineKeyboard","rows":[[
                {"text":"帮助","type":{"@type":"inlineKeyboardButtonTypeUrl","url":"https://example.org/"}},
                {"text":"参加","type":{"@type":"inlineKeyboardButtonTypeCallback","data":"YQ=="}},
                {"text":title,"type":{"@type":"inlineKeyboardButtonTypeCopyText","text":"secret payload"}}
            ]]}
        }}))?;
        app.wait_for("inline-713-0-2")?;
        for (col, action) in ["打开链接", "发送给机器人", "复制文本"]
            .into_iter()
            .enumerate()
        {
            let id = format!("inline-713-0-{col}");
            let screen = app.screen();
            let layout = screen.layout(&id)?.unwrap();
            assert!(
                !layout.clipped && layout.bounds.size.height.0 >= 44.,
                "{id}: {layout:?}"
            );
            assert_eq!(
                screen.accessibility_description(&id)?.as_deref(),
                Some(action)
            );
        }
        assert!(app.shows(title));
        assert!(!app.shows("secret payload"));
        app.press("inline-713-0-2")?;
        app.wait_for("该消息禁止复制")
    })
}

#[test]
fn search_chip_exposes_pressed_state_without_rewriting_its_label() -> Result<(), String> {
    demo(1000., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.press_key("mod+f")?;
        app.wait_for("filter-Photo")?;
        assert_eq!(
            app.screen().accessibility_state("filter-Photo")?.pressed,
            Some(Checked::False)
        );
        app.press("filter-Photo")?;
        app.wait_for("result-2")?;
        app.wait_for("id:filter-Photo >> text:图片")?;
        assert_eq!(
            app.screen().accessibility_state("filter-Photo")?.pressed,
            Some(Checked::True)
        );
        Ok(())
    })
}

#[test]
fn search_and_shared_media_keep_real_brackets_and_mask_spoilers() -> Result<(), String> {
    let results = json!({"@type":"foundChatMessages","messages":[
        {"id":801,"chat_id":1,"content":{"@type":"messagePhoto",
            "photo":{"sizes":[{"width":32,"height":20,"photo":{"id":881}}]}}},
        {"id":802,"chat_id":1,"content":{"@type":"messageText","text":{"text":"[图片] 测试"}}},
        {"id":803,"chat_id":1,"content":{"@type":"messagePhoto",
            "photo":{"sizes":[{"width":32,"height":20,"photo":{"id":883}}]},
            "caption":{"text":"abc secret","entities":[{"offset":4,"length":6,"type":{"@type":"textEntityTypeSpoiler"}}]}}}
    ]});
    demo_at(1150., 1150., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        for prefix in ["result", "info-hit"] {
            if prefix == "result" {
                app.press_key("mod+f")?;
                app.wait_for("filter-Photo")?;
                app.press("filter-Photo")?;
                app.wait_for("result-2")?;
            } else {
                app.press("dismiss")?;
                app.wait_for_gone("search", Duration::from_secs(2))?;
                app.press("details-open")?;
                app.wait_for("info-media-Document")?;
                app.press("info-media-Document")?;
                app.wait_for("暂无内容")?;
            }
            app.send_host_event("fixture", results.clone())?;
            for (id, expected) in [(801, "图片"), (802, "[图片] 测试"), (803, "abc ██")] {
                app.wait_for(&format!("id:{prefix}-{id} >> text:{expected}"))?;
            }
            assert!(!app.shows(&format!("id:{prefix}-801 >> text:[图片]")));
            assert!(!app.screen().texts().iter().any(|t| t.contains("secret")));
        }
        Ok(())
    })
}

#[test]
fn touch_viewer_shows_playback_state_instead_of_desktop_key_hints() -> Result<(), String> {
    demo_at(390., 844., |app| {
        let gif = teleaf_core::animation::gif_fixture();
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewMessage","message":{
                "id":714,"chat_id":1,"content":{"@type":"messageAnimation","animation":{
                    "width":24,"height":12,"mime_type":"image/gif",
                    "animation":{"id":884,"local":{"is_downloading_completed":true,"path":gif.path}}
                }}
            }}),
        )?;
        app.wait_for("preview-714")?;
        app.press("preview-714")?;
        app.wait_for("preview-pixels")?;
        app.press("toggle-anim")?;
        app.wait_for("已暂停")?;
        assert!(!app.shows("Space 继续"));
        app.press("toggle-anim")?;
        app.wait_for("播放中")
    })
}

#[test]
fn quote_return_button_restores_the_selected_message() -> Result<(), String> {
    demo(1050., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewMessage","message":{
                "id":715,"chat_id":1,"reply_to":{"@type":"messageReplyToMessage","chat_id":1,
                    "message_id":3,"quote":{"text":{"text":"Quoted passage"}}},
                "content":{"@type":"messageText","text":{"text":"New reply"}}
            }}),
        )?;
        app.wait_for("Quoted passage")?;
        app.press("Quoted passage")?;
        app.wait_for("return-from-quote")?;
        assert!(snapshot(app)?.contains("selected=Some(3)"));
        app.press("返回原位置")?;
        app.wait_for_gone("return-from-quote", Duration::from_secs(2))?;
        assert!(snapshot(app)?.contains("selected=Some(715)"));
        Ok(())
    })
}
