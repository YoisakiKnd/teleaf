use super::*;
use serde_json::json;

fn gone(app: &mut Headless, id: &str) -> Result<(), String> {
    app.wait_for_gone(id, Duration::from_secs(2))
}
fn click(app: &mut Headless, id: &str) -> Result<(), String> {
    app.wait_for(id)?;
    app.press(id)
}

#[test]
fn ime_owns_shortcuts_until_unmarked() -> Result<(), String> {
    demo(900., |a| {
        a.press("chat-1")?;
        a.wait_for("bubble-5")?;
        a.hover("bubble-5")?;
        click(a, "reply-5")?;
        a.compose("composer", "ni")?;
        a.press_key("mod+k")?;
        gone(a, "switcher")?;
        a.press_key("escape")?;
        a.wait_for("mode=Reply(5)")?;
        a.compose("composer", "")?;
        a.press_key("mod+k")?;
        a.wait_for("switcher")
    })
}

#[test]
fn stress_switch_overlay_search_and_preview_release() -> Result<(), String> {
    demo(1100., |a| {
        for _ in 0..25 {
            a.press("chat-2")?;
            a.wait_for("bot-1")?;
            a.press("chat-1")?;
            a.wait_for("preview-2")?;
        }
        for _ in 0..30 {
            a.press("quick")?;
            a.wait_for("switcher")?;
            a.press_key("escape")?;
            gone(a, "switcher")?;
        }
        for _ in 0..20 {
            a.press("find")?;
            click(a, "filter-Photo")?;
            click(a, "result-2")?;
            gone(a, "search")?;
            click(a, "preview-2")?;
            a.wait_for_within("preview-pixels", Duration::from_secs(10))?;
            a.press("close-preview")?;
            gone(a, "viewer")?;
            let state = snapshot(a)?;
            assert!(
                state.contains("previews=0")
                    && state.contains("history=5 search=0")
                    && state.contains("multi=0 overlay=None"),
                "{state}"
            );
            assert_eq!(a.screen().count("timeline")?, 1);
            assert!(a.screen().texts().len() < 130);
        }
        a.wait(Duration::from_millis(850))?;
        let settled = snapshot(a)?;
        assert!(
            settled.contains("deadline=false")
                && (0..=2).any(|n| settled.contains(&format!("frames={n} "))),
            "{settled}"
        );
        a.wait(Duration::from_millis(500))?;
        assert_eq!(settled, snapshot(a)?);
        Ok(())
    })
}

#[test]
fn switcher_filters_and_global_hit_opens_context() -> Result<(), String> {
    demo(390., |a| {
        a.press_key("mod+k")?;
        a.wait_for("quick-query")?;
        a.type_text("quick-query", "产品")?;
        gone(a, "quick-2")?;
        click(a, "quick-1")?;
        a.wait_for("room")?;
        a.type_text("composer", "草稿")?;
        a.press_key("mod+k")?;
        click(a, "全局消息")?;
        a.type_text("quick-query", "cargo test")?;
        click(a, "hit-2-1")?;
        gone(a, "switcher")?;
        a.wait_for("comments-1")?;
        assert!(snapshot(a)?.contains("selected=Some(1)"));
        Ok(())
    })
}
#[test]
fn search_filters_jump_and_restore_draft() -> Result<(), String> {
    demo(1000., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        a.type_text("composer", "preserve")?;
        a.press_key("mod+f")?;
        click(a, "filter-Photo")?;
        click(a, "result-2")?;
        gone(a, "search")?;
        assert!(snapshot(a)?.contains("search=0 selected=Some(2)"));
        assert_eq!(a.screen().input_text("composer")?, Some("preserve"));
        a.press("find")?;
        a.type_text("keyword", "演示回复")?;
        a.press_key("enter")?;
        a.wait_for("result-3")?;
        a.wait_for("thumbnail-4")?;
        a.press("preview-4")?;
        a.wait_for("preview-pixels")?;
        a.press("close-preview")?;
        a.wait_for("result-3")?;
        a.press("dismiss")?;
        gone(a, "search")?;
        a.press_key("mod+b")?;
        gone(a, "sidebar")?;
        a.press_key("mod+b")?;
        a.wait_for("sidebar")
    })
}
#[test]
fn multi_select_preflight_forward_and_delete() -> Result<(), String> {
    demo(1100., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        a.press("multi")?;
        click(a, "select-4")?;
        click(a, "select-5")?;
        a.wait_for("已选 2")?;
        a.press("batch-forward")?;
        a.wait_for("全部可转发 · 确认转发")?;
        a.type_text("forward-query", "小林")?;
        a.press("作为副本")?;
        a.press("移除说明")?;
        click(a, "target-2")?;
        click(a, "forward-confirm")?;
        gone(a, "batch")?;
        a.wait_for("bubble-5")?;
        a.right_click("bubble-5")?;
        click(a, "menu-ToggleMultiSelect")?;
        click(a, "select-4")?;
        a.press("batch-delete")?;
        a.wait_for("0 条仅为自己删除 · 0 条无法删除将跳过")?;
        click(a, "revoke")?;
        a.wait_for("为所有人删除")?;
        a.press("取消")?;
        a.wait_for("已选 2")?;
        a.press("batch-delete")?;
        click(a, "确认删除")?;
        gone(a, "message-4")?;
        gone(a, "message-5")?;
        a.wait_for("message-3")
    })
}
#[test]
fn chat_actions_dock_drawer_and_choice() -> Result<(), String> {
    demo(1200., |a| {
        a.press("chat-1")?;
        click(a, "details-open")?;
        a.wait_for("@teleaf_product")?;
        a.press("mute")?;
        a.wait_for("取消静音")?;
        a.press("pin-chat")?;
        a.wait_for("取消置顶")?;
        a.press("定时静音")?;
        click(a, "8 小时")?;
        a.wait_for("details")?;
        a.set_viewport(Size::new(px(820.), px(900.)))?;
        a.wait_for("room")?;
        a.press("共享媒体")?;
        click(a, "filter-Photo")?;
        a.wait_for("result-2")?;
        a.press_key("escape")?;
        gone(a, "search")?;
        a.press_key("escape")?;
        a.wait_for("room")
    })
}
#[test]
fn forum_and_bot_and_comments_round_trip() -> Result<(), String> {
    demo(1100., |a| {
        a.press("chat-3")?;
        click(a, "话题")?;
        click(a, "topic-11")?;
        a.wait_for("# 设计评审")?;
        a.wait_for("message-3")?;
        gone(a, "message-5")?;
        a.press("退出话题")?;
        a.wait_for("message-5")?;
        a.press("chat-2")?;
        click(a, "inline-1-0-1")?;
        a.wait_for("inline-1-0-1")?;
        a.wait(Duration::from_millis(150))?;
        assert!(a.screen().texts().iter().any(|t| t.contains("已触发回调")));
        click(a, "comments-1")?;
        a.wait_for("这是关联讨论群中的评论")?;
        a.press("返回原帖")?;
        a.wait_for("comments-1")?;
        a.wait_for("bubble-1")?;
        a.right_click("bubble-1")?;
        click(a, "menu-OpenMessageLink")?;
        a.wait_for("会话 · @teleaf_product")?;
        a.press_key("escape")?;
        gone(a, "links")
    })
}
#[test]
fn settings_storage_and_proxy_lifecycle() -> Result<(), String> {
    demo(900., |a| {
        a.press_key("mod+,")?;
        click(a, "深色")?;
        a.wait_for("✓ 深色")?;
        a.press("storage")?;
        a.wait_for("缓存 · 0 B")?;
        let downloads = tempfile::tempdir().unwrap();
        a.on_pick_paths(vec![downloads.path().to_owned()])?;
        a.press("pick-downloads")?;
        a.wait_for(downloads.path().to_str().unwrap())?;
        a.press("恢复默认目录")?;
        a.wait_for("系统默认目录")?;
        a.press("清理缓存")?;
        a.wait_for("optimize")?;
        a.press_key("escape")?;
        gone(a, "optimize")?;
        a.press("清理缓存")?;
        a.press("optimize")?;
        a.press("proxy-open")?;
        click(a, "ProxyPing-1")?;
        a.wait_for("未启用 · 42 ms")?;
        a.press("ProxyToggle-1")?;
        a.wait_for("停用")?;
        a.press("添加代理")?;
        a.press("MTProto")?;
        a.press("保存并启用")?;
        a.wait_for("MTProto 代理必须填写 Secret")?;
        a.press("HTTP")?;
        a.clear("proxy-field-1")?;
        a.type_text("proxy-field-1", "8080")?;
        a.press("保存并启用")?;
        a.wait_for("HTTP 127.0.0.1:8080")?;
        a.press("全部停用")?;
        gone(a, "停用")?;
        a.press("ProxyDelete-2")?;
        gone(a, "proxy-2")?;
        a.press("添加代理")?;
        a.press_key("escape")?;
        gone(a, "proxy-form")?;
        a.press_key("escape")?;
        a.wait_for("settings")?;
        a.press("back-settings")?;
        gone(a, "settings")
    })
}
#[test]
fn sticker_pack_search_queue_and_expanded_reactions() -> Result<(), String> {
    demo(960., |a| {
        a.press("chat-1")?;
        a.wait_for("bubble-5")?;
        a.right_click("bubble-5")?;
        click(a, "menu-React")?;
        click(a, "🔥")?;
        a.wait_for("🔥 1 ✓")?;
        a.press("emoji")?;
        a.press("id:picker >> 贴纸")?;
        a.wait_for("tile-100")?;
        click(a, "收藏")?;
        a.press("GIF")?;
        a.type_text("sticker-query", "hello")?;
        a.press("查找")?;
        a.wait_for("sticker-0")?;
        a.press("演示贴纸包")?;
        click(a, "查看贴纸包")?;
        click(a, "[卸载贴纸包] · 已安装")?;
        click(a, "attach")?;
        click(a, "queue")?;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("nsh.json");
        a.type_text("path", path.to_str().unwrap())?;
        a.press("加入")?;
        a.wait_for("nsh.json")?;
        a.press("照片压缩")?;
        a.press("剧透")?;
        a.wait_for("✓ 剧透")?;
        a.press("原文件")?;
        a.type_text("caption", "你好")?;
        a.press("remove-0")?;
        gone(a, "nsh.json")?;
        assert_eq!(a.screen().input_text("caption")?, Some("你好"));
        a.press("取消")?;
        gone(a, "attachments")
    })
}
#[test]
fn clipboard_worker_stages_files_pixels_and_caption() -> Result<(), String> {
    demo(960., |a| {
        a.press("chat-1")?;
        click(a, "attach")?;
        click(a, "queue")?;
        for (kind, expected) in [
            ("files", "nsh.json"),
            ("image", "2 / 10 项"),
            ("caption text", "已粘贴剪贴板文字"),
        ] {
            a.send_host_event("paste", json!(kind))?;
            a.press("从剪贴板粘贴")?;
            a.wait_for(expected)?;
        }
        assert_eq!(a.screen().input_text("caption")?, Some("caption text"));
        a.press("remove-1")?;
        a.wait_for("1 / 10 项")?;
        a.press("send-queue")?;
        a.wait_for("message-101")
    })
}

#[test]
fn polls_and_instant_view() -> Result<(), String> {
    demo(1100., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        let message = |id, content| json!({"@type":"updateNewMessage","message":{"@type":"message","chat_id":1,"id":id,"is_outgoing":true,"content":content}});
        a.send_host_event("fixture",message(110,json!({"@type":"messagePoll","poll":{"id":"72","question":{"text":"Pick two"},"type":{"@type":"pollTypeRegular","allow_multiple_answers":true},"options":[{"text":"First"},{"text":"Second"}]}})))?;
        click(a, "vote-110-0")?;
        a.press("vote-110-1")?;
        a.wait_for("● Second")?;
        a.press("提交选择")?;
        gone(a, "choice")?;
        a.send_host_event("fixture",message(111,json!({"@type":"messagePoll","poll":{"id":"73","question":"Quiz","type":{"@type":"pollTypeQuiz","correct_option_id":1,"explanation":"Quiz feedback"},"options":[{"text":"No","is_chosen":true},{"text":"Yes"}]}})))?;
        a.wait_for("poll-111")?;
        a.wait_for("Quiz feedback")?;
        let url = "https://telegra.ph/test";
        a.send_host_event("fixture",message(112,json!({"@type":"messageText","text":{"text":url,"entities":[{"offset":0,"length":url.len(),"type":{"@type":"textEntityTypeUrl"}}]}})))?;
        a.wait_for("bubble-112")?;
        a.right_click("bubble-112")?;
        click(a, "menu-OpenMessageLink")?;
        click(a, "link-0")?;
        a.wait_for("reader")?;
        a.wait_for("无法获取文章，请使用浏览器")?;
        a.send_host_event("fixture",json!({"@type":"webPageInstantView","is_full":true,"page_blocks":[{"@type":"pageBlockTitle","title":"Title"},{"@type":"pageBlockParagraph","text":"Body"}]}))?;
        a.wait_for("Title")?;
        a.wait_for("Body")?;
        a.press("dismiss")?;
        gone(a, "reader")
    })
}

#[test]
fn grouped_authors_and_album_cells_survive_selection() -> Result<(), String> {
    demo(1024., |a| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tile.png");
        ::image::RgbImage::new(40, 26).save(&path).unwrap();
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        for i in 1..=5 {
            let content = if i <= 2 {
                json!({"@type":"messageText","text":{"text":format!("Group {i}")}})
            } else {
                json!({"@type":"messagePhoto","photo":{"sizes":[{"width":40,"height":26,"photo":{"id":900+i,"local":{"is_downloading_completed":true,"path":path}}}]}})
            };
            a.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":110+i,"chat_id":1,"date":1700000000+i*45,"sender_id":{"@type":"messageSenderUser","user_id":101},"media_album_id":if i<=2{0}else{25},"content":content}}))?;
        }
        a.wait_for("author-111")?;
        assert!(a.screen().layout("author-112")?.is_none());
        a.wait_for("album-113")?;
        for id in 113..=115 {
            a.wait_for(&format!("thumbnail-{id}"))?;
        }
        let rect = |id| a.screen().layout(id).unwrap().unwrap().bounds.origin;
        assert!(rect("thumbnail-113").x < rect("thumbnail-114").x);
        assert!(rect("thumbnail-113").y < rect("thumbnail-115").y);
        a.right_click("thumbnail-114")?;
        a.wait_for("menu-AlbumForward")?;
        click(a, "menu-details")?;
        a.wait_for("114")?;
        a.press_key("escape")?;
        gone(a, "message-menu")?;
        a.press("multi")?;
        a.wait_for("thumbnail-115")?;
        a.press("select-115")?;
        a.wait_for("已选 1")
    })
}

#[test]
fn inline_sidebar_search_tab_toggle_and_saved_messages() -> Result<(), String> {
    demo(1080., |a| {
        // Desktop ⌘K turns the left sidebar into an inline search panel without hiding it.
        a.press_key("mod+k")?;
        a.wait_for("switcher")?;
        a.wait_for("quick-query")?;
        assert!(a.screen().layout("sidebar")?.is_some());
        assert!(a.screen().layout("chats")?.is_none());
        a.press_key("tab")?;
        a.type_text("quick-query", "cargo test")?;
        click(a, "hit-2-1")?;
        gone(a, "switcher")?;
        a.wait_for("chats")?;
        a.wait_for("comments-1")
    })
}

#[test]
fn desktop_up_arrow_edits_last_outgoing_and_tui_keys_navigate() -> Result<(), String> {
    demo(1060., |a| {
        a.press("chat-1")?;
        a.wait_for("bubble-5")?;
        // Focus empty composer and press Up arrow -> edits last outgoing message (id 5).
        a.type_text("composer", "x")?;
        a.clear("composer")?;
        a.press_key("up")?;
        a.wait_for("mode=Edit(5)")?;
        assert!(
            a.screen()
                .input_text("composer")?
                .unwrap_or("")
                .contains("点击输入框")
        );
        a.press_key("escape")?;
        a.wait_for("mode=Send")?;

        // F1 opens keyboard help dialog; F9 opens proxy settings from anywhere.
        a.press_key("f1")?;
        a.wait_for("help")?;
        a.press_key("escape")?;
        gone(a, "help")?;
        a.press_key("f9")?;
        a.wait_for("proxies")?;
        a.press_key("escape")?;
        gone(a, "proxies")?;

        // Alt+Down switches to next chat in folder without touching the mouse.
        a.press_key("alt+down")?;
        a.wait_for("bot-1")?;
        a.press_key("alt+up")?;
        a.wait_for("bubble-5")
    })
}

#[test]
fn proportional_media_aspect_ratios_and_rich_detail_cards() -> Result<(), String> {
    use crate::views::timeline::fit_media_box;
    // Landscape 2:1 -> wide horizontal card, Portrait 9:16 -> tall vertical card, Square 1:1 -> square.
    let (lw, lh) = fit_media_box(1280, 640, false);
    let (pw, ph) = fit_media_box(1080, 1920, false);
    let (sw, sh) = fit_media_box(1024, 1024, false);
    assert!(lw > lh * 1.9, "landscape {lw}x{lh}");
    assert!(ph > pw * 1.6, "portrait {pw}x{ph}");
    assert_eq!(sw, sh, "square {sw}x{sh}");

    demo(1040., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        let inject = |id, content| json!({"@type":"updateNewMessage","message":{"@type":"message","chat_id":1,"id":id,"content":content}});
        a.send_host_event(
            "fixture",
            inject(
                120,
                json!({"@type":"messageLocation","location":{"latitude":35.6812,"longitude":139.7671},"venue":{"title":"东京站","address":"丸之内 1-9"}}),
            ),
        )?;
        a.send_host_event(
            "fixture",
            inject(
                121,
                json!({"@type":"messageContact","contact":{"first_name":"佐藤","last_name":"葵","phone_number":"+81 90 0000 1234"}}),
            ),
        )?;
        a.send_host_event(
            "fixture",
            inject(
                122,
                json!({"@type":"messageCall","duration":125,"discard_reason":{"@type":"callDiscardReasonHungUp"}}),
            ),
        )?;
        a.wait_for("location-120")?;
        a.wait_for("东京站")?;
        a.wait_for("contact-121")?;
        a.wait_for("佐藤 葵")?;
        a.wait_for("call-122")?;
        assert!(
            !a.screen().texts().iter().any(|t| t.contains("[位置]")
                || t.contains("[联系人]")
                || t.contains("[来电通话]")),
            "Rich GUI cards must replace raw TUI bracket strings"
        );
        Ok(())
    })
}

#[test]
fn search_toggle_closes_results_and_preserves_the_draft() -> Result<(), String> {
    demo(900., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        a.type_text("composer", "待发送")?;
        a.press("find")?;
        click(a, "filter-Photo")?;
        a.wait_for("result-2")?;
        a.press("find")?;
        gone(a, "search")?;
        assert!(snapshot(a)?.contains("search=0"));
        assert_eq!(a.screen().input_text("composer")?, Some("待发送"));
        Ok(())
    })
}

#[test]
fn hovering_does_not_move_or_rewrap_a_bubble() -> Result<(), String> {
    for width in [720., 1024.] {
        demo(width, |a| {
            a.press("chat-1")?;
            a.wait_for("thumbnail-2")?;
            for id in [1, 5] {
                let bubble = format!("bubble-{id}");
                let rect = a.screen().layout(&bubble)?.unwrap().bounds;
                a.hover(&bubble)?;
                let more = format!("menu-{id}");
                a.wait_for(&more)?;
                let action = a.screen().layout(&more)?.unwrap();
                let room = a.screen().layout("room")?.unwrap().bounds;
                assert!(!action.clipped && !action.hidden, "{action:?}");
                assert!(action.bounds.origin.x >= room.origin.x);
                assert!(
                    action.bounds.origin.x + action.bounds.size.width
                        <= room.origin.x + room.size.width
                );
                assert_eq!(rect, a.screen().layout(&bubble)?.unwrap().bounds);
                if width >= 1024. {
                    a.wait_for(&format!("reply-{id}"))?;
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn emoji_preview_follows_pointer_and_click_docks_it() -> Result<(), String> {
    demo(1150., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        a.type_text("composer", "draft")?;
        a.hover("emoji")?;
        a.hover("composer")?;
        a.wait(Duration::from_millis(250))?;
        assert!(a.screen().layout("picker")?.is_none());
        a.hover("emoji")?;
        a.wait_for("picker")?;
        let room = a.screen().layout("room")?.unwrap().bounds;
        let card = a.screen().layout("picker")?.unwrap().bounds;
        let editor = a.screen().layout("composer")?.unwrap().bounds;
        assert!(card.origin.x > room.origin.x && card.right() < room.right());
        assert!(card.bottom() <= editor.origin.y);
        a.hover("🎉")?;
        a.wait(Duration::from_millis(300))?;
        assert!(a.screen().layout("picker")?.is_some());
        a.hover("composer")?;
        gone(a, "picker")?;

        a.hover("emoji")?;
        a.wait_for("picker")?;
        a.press("emoji")?;
        a.settle();
        let sidebar = a.screen().layout("picker")?.unwrap().bounds;
        assert!(a.screen().layout("composer")?.unwrap().bounds.right() < sidebar.origin.x);
        assert_eq!(sidebar.right(), room.right());
        assert_eq!(sidebar.origin.y, room.origin.y);
        assert!(a.screen().layout("multi")?.unwrap().bounds.right() <= sidebar.origin.x);
        a.press("🎉")?;
        a.settle();
        assert_eq!(a.screen().input_text("composer")?, Some("draft🎉"));
        click(a, "GIF")?;
        a.type_text("sticker-query", "hello")?;
        a.set_viewport(Size::new(px(932.), px(700.)))?;
        a.settle();
        let panel = a.screen().layout("picker")?.unwrap().bounds;
        assert_eq!(panel.size.width, px(292.));
        assert_eq!(
            panel.origin.x - a.screen().layout("room")?.unwrap().bounds.origin.x,
            px(380.)
        );
        assert!(!a.screen().layout("close-picker")?.unwrap().clipped);
        a.set_viewport(Size::new(px(931.), px(700.)))?;
        a.wait_for("picker-backdrop")?;
        a.set_viewport(Size::new(px(1150.), px(700.)))?;
        gone(a, "picker-backdrop")?;
        assert_eq!(a.screen().input_text("sticker-query")?, Some("hello"));
        a.press("picker-layout")?;
        a.wait_for("picker-backdrop")?;
        assert_eq!(a.screen().input_text("sticker-query")?, Some("hello"));
        a.press("picker-layout")?;
        gone(a, "picker-backdrop")?;
        a.press("close-picker")?;
        gone(a, "picker")
    })
}

#[test]
fn emoji_panel_stays_inside_small_chat_above_composer() -> Result<(), String> {
    demo_at(380., 520., |a| {
        a.press("chat-1")?;
        click(a, "emoji")?;
        a.wait_for("picker-backdrop")?;
        for id in ["picker-layout", "🎉"] {
            let panel = a.screen().layout("picker")?.unwrap();
            let room = a.screen().layout("room")?.unwrap().bounds;
            let editor = a.screen().layout("composer")?.unwrap().bounds;
            assert!(!panel.clipped && panel.bounds.origin.x >= room.origin.x);
            assert!(
                panel.bounds.right() <= room.right() && panel.bounds.bottom() <= editor.origin.y
            );
            a.press(id)?;
            a.settle();
        }
        gone(a, "picker")?;
        assert_eq!(a.screen().input_text("composer")?, Some("🎉"));
        a.press("emoji")?;
        a.wait_for("picker")?;
        a.press_key("escape")?;
        gone(a, "picker")
    })
}

#[test]
fn repeat_from_menu_and_hover_keeps_draft_and_media() -> Result<(), String> {
    demo(1100., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        a.type_text("composer", "保留草稿")?;
        a.right_click("body-3")?;
        click(a, "menu-details")?;
        a.wait_for("消息 ID")?;
        click(a, "menu-back")?;
        click(a, "menu-Repeat")?;
        gone(a, "message-menu")?;
        a.wait_for("bubble-101")?;
        a.wait_for("已复读到当前会话")?;
        assert_eq!(a.screen().input_text("composer")?, Some("保留草稿"));
        a.hover("bubble-2")?;
        click(a, "repeat-2")?;
        a.wait_for("thumbnail-102")?;
        assert_eq!(a.screen().input_text("composer")?, Some("保留草稿"));
        assert!(snapshot(a)?.contains("history=7"));
        Ok(())
    })
}

#[test]
fn chat_menu_visits_the_clicked_chat() -> Result<(), String> {
    demo(1000., |a| {
        a.press("chat-1")?;
        a.wait_for("bubble-5")?;
        a.right_click("chat-2")?;
        a.wait_for("chat-menu-2")?;
        a.press("chat-menu-search")?;
        a.wait_for("keyword")?;
        a.wait_for("bot-1")?;
        a.press("find")?;
        gone(a, "search")?;
        a.right_click("chat-1")?;
        a.wait_for("chat-menu-1")?;
        a.press("chat-menu-info")?;
        a.wait_for("details")?;
        a.press("back-details")?;
        a.wait_for("bubble-5")
    })
}

#[test]
fn menu_shortcut_repeats_the_context_message() -> Result<(), String> {
    demo(1024., |a| {
        a.press("chat-1")?;
        a.wait_for("body-3")?;
        a.right_click("body-3")?;
        a.wait_for("menu-Repeat")?;
        a.press_key("shift+d")?;
        gone(a, "message-menu")?;
        a.wait_for("bubble-101")?;
        a.wait_for("已复读到当前会话")
    })
}
