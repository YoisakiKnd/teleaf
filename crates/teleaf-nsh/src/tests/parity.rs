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
fn sent_photo_with_missing_original_redownloads_and_reopens() -> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let thumb = temp.path().join("thumb.png");
    ::image::RgbaImage::from_pixel(16, 8, ::image::Rgba([103, 152, 207, 255]))
        .save(&thumb)
        .unwrap();
    let deleted = temp.path().join("deleted-original.jpg");
    demo(980., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        let file = |id, path: &std::path::Path| json!({"id":id,"local":{"is_downloading_completed":true,"path":path}});
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewMessage","message":{"id":424,"is_outgoing":true,"chat_id":1,
            "content":{"@type":"messagePhoto","photo":{"sizes":[
                {"width":16,"height":8,"photo":file(975,&thumb)},
                {"width":1600,"height":800,"photo":file(976,&deleted)}]}}}}),
        )?;
        app.wait_for("thumbnail-424")?;
        for _ in 0..2 {
            app.press("preview-424")?;
            app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
            assert!(
                !app.screen()
                    .texts()
                    .iter()
                    .any(|line| line.contains("os error"))
            );
            app.press("close-preview")?;
            gone(app, "preview-pixels")?;
        }
        Ok(())
    })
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
fn daily_drag_copies_only_the_selected_text() -> Result<(), String> {
    use nsh_core::platform::Os;
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    for (os, copy) in [(Os::MacOs, "mod+c"), (Os::Windows, "ctrl+c")] {
        let mut cfg = EngineConfig::new(windowed_root::<DemoRoot>());
        cfg.viewport = Size::new(px(1150.), px(1200.));
        cfg.environment.os = os;
        cfg.content_culling = true;
        let mut a = Headless::start(cfg).unwrap();
        a.wait_for("chat-1")?;
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        let body = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        a.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":84,"chat_id":1,"content":{"@type":"messageText","text":{"text":body}}}}))?;
        a.wait_for("body-84")?;
        a.drag("body-84", Point::new(px(85.), px(0.)), Default::default())?;
        a.press_key(copy)?;
        let screen = a.screen();
        let copied = screen.clipboard().unwrap_or_default();
        assert!(
            !copied.is_empty() && body.contains(copied) && copied.len() < body.len(),
            "expected partial copy, got {copied:?}"
        );
        let copied = copied.to_owned();
        // Revoke after a different selection has already been drawn.
        a.drag("body-84", Point::new(px(-58.), px(0.)), Default::default())?;
        a.send_host_event("fixture",json!({"@type":"updateChatHasProtectedContent","chat_id":1,"has_protected_content":true}))?;
        a.press_key(copy)?;
        assert_eq!(a.screen().clipboard(), Some(copied.as_str()));
        a.drag("body-84", Point::new(px(-58.), px(0.)), Default::default())?;
        a.press_key(copy)?;
        assert_eq!(a.screen().clipboard(), Some(copied.as_str()));
    }
    Ok(())
}

#[test]
fn daily_search_live_step_pins_and_draft() -> Result<(), String> {
    demo_at(1100., 1200., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        a.type_text("composer", "keep draft")?;
        a.press("find")?;
        a.type_text("keyword", "图片")?;
        a.wait_for("result-5")?;
        a.wait_for("result-2")?;
        a.press("search-next")?;
        a.wait_for("1 / 2")?;
        assert!(snapshot(a)?.contains("search=2 selected=Some(5)"));
        a.press("search-next")?;
        a.wait_for("2 / 2")?;
        assert!(snapshot(a)?.contains("search=2 selected=Some(2)"));
        a.press("search-prev")?;
        a.wait_for("1 / 2")?;
        a.press("dismiss")?;
        assert_eq!(a.screen().input_text("composer")?, Some("keep draft"));
        a.press("chat-2")?;
        click(a, "all-pins")?;
        a.wait_for("result-1")?;
        click(a, "result-2")?;
        gone(a, "search")?;
        assert!(snapshot(a)?.contains("selected=Some(2)"));
        a.press("收起")?;
        gone(a, "all-pins")?;
        a.press("find")?;
        click(a, "filter-Pinned")?;
        a.wait_for("result-1")?;
        a.wait_for("result-2")?;
        a.press("multi")?;
        gone(a, "search")?;
        click(a, "bubble-2")?;
        a.wait_for("已选 1")?;
        a.press_key("escape")?;
        gone(a, "batch")?;
        Ok(())
    })
}

#[test]
fn daily_multiselect_uses_whole_bubbles_and_forward_destination() -> Result<(), String> {
    demo_at(1150., 1150., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        a.press("multi")?;
        click(a, "bubble-3")?;
        a.wait_for("已选 1")?;
        a.press("preview-4")?;
        a.wait_for("已选 2")?;
        assert!(!a.shows("viewer"));
        a.press("batch-forward")?;
        a.wait_for("全部可转发")?;
        assert!(!a.shows("forward-confirm") && !a.shows("forward-open"));
        click(a, "target-3")?;
        a.wait_for("recipient-3")?;
        assert!(a.screen().selected("target-3")?);
        click(a, "target-2")?;
        a.wait_for("id:recipient-2 >> @xiaolin_demo")?;
        assert!(a.screen().selected("target-2")?);
        assert!(!a.screen().selected("target-3")? && !a.shows("recipient-3"));
        a.wait_for("forward-confirm")?;
        click(a, "forward-open")?;
        gone(a, "batch")?;
        a.wait_for("all-pins")
    })
}

#[test]
fn daily_forward_origin_opens_channel_post_without_guessing_hidden_authors() -> Result<(), String> {
    demo_at(1150., 1250., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        for (id, origin) in [
            (
                70,
                json!({"@type":"messageOriginHiddenUser","sender_name":"private"}),
            ),
            (
                71,
                json!({"@type":"messageOriginChannel","chat_id":2,"message_id":1}),
            ),
        ] {
            a.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"chat_id":1,"id":id,"forward_info":{"origin":origin},"content":{"@type":"messageText","text":{"text":"forward"}}}}))?;
        }
        a.wait_for("forward-origin-71")?;
        assert!(!a.shows("forward-origin-70"));
        a.press("forward-origin-71")?;
        a.wait_for("all-pins")?;
        a.wait_for("message-1")?;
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
        a.wait_for("全部可转发")?;
        a.type_text("forward-query", "小林")?;
        a.press("作为副本")?;
        a.press("移除说明")?;
        assert!(!a.shows("forward-confirm") && !a.shows("forward-open"));
        click(a, "target-2")?;
        a.wait_for("id:recipient-2 >> @xiaolin_demo")?;
        assert!(a.screen().selected("target-2")?);
        assert_checked(a, "forward-copy", Checked::True)?;
        assert_checked(a, "forward-strip", Checked::True)?;
        click(a, "forward-confirm")?;
        gone(a, "batch")?;
        a.wait_for("bubble-5")?;
        a.right_click("bubble-5")?;
        click(a, "menu-ToggleMultiSelect")?;
        click(a, "select-4")?;
        a.press("batch-delete")?;
        a.wait_for("0 条仅为自己删除 · 0 条无法删除将跳过")?;
        assert_checked(a, "revoke", Checked::True)?;
        click(a, "revoke")?;
        a.wait_for("为所有人删除")?;
        assert_checked(a, "revoke", Checked::False)?;
        a.press("取消")?;
        a.wait_for("已选 2")?;
        a.press("batch-delete")?;
        a.wait_for("0 条仅为自己删除 · 0 条无法删除将跳过")?;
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
        a.press("搜索消息")?;
        click(a, "filter-Photo")?;
        a.wait_for("result-2")?;
        a.press_key("escape")?;
        gone(a, "search")?;
        a.press_key("escape")?;
        a.wait_for("room")
    })
}
#[test]
fn topic_and_discussion_drafts_survive_navigation_without_leaking_into_parent() -> Result<(), String>
{
    demo(1100., |a| {
        a.press("chat-3")?;
        a.wait_for("composer")?;
        a.type_text("composer", "主会话草稿")?;
        click(a, "话题")?;
        click(a, "topic-11")?;
        a.wait_for("id:active-topic-11 >> 设计评审")?;
        a.type_text("composer", "评审回复")?;
        a.press("退出话题")?;
        a.wait_for("message-5")?;
        assert_eq!(a.screen().input_text("composer")?, Some("主会话草稿"));
        click(a, "话题")?;
        click(a, "topic-11")?;
        a.wait_for("id:active-topic-11 >> 设计评审")?;
        assert_eq!(a.screen().input_text("composer")?, Some("评审回复"));
        a.press("chat-2")?;
        click(a, "comments-1")?;
        a.wait_for("这是关联讨论群中的评论")?;
        a.type_text("composer", "评论草稿")?;
        a.press("返回原帖")?;
        a.wait_for("comments-1")?;
        assert_ne!(a.screen().input_text("composer")?, Some("评论草稿"));
        click(a, "comments-1")?;
        a.wait_for("这是关联讨论群中的评论")?;
        assert_eq!(a.screen().input_text("composer")?, Some("评论草稿"));
        Ok(())
    })
}

#[test]
fn forum_and_bot_and_comments_round_trip() -> Result<(), String> {
    demo(1100., |a| {
        a.press("chat-3")?;
        click(a, "话题")?;
        click(a, "topic-11")?;
        a.wait_for("id:active-topic-11 >> 设计评审")?;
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
        a.wait_for("@teleaf_product")?;
        a.wait_for("打开会话")?;
        a.press_key("escape")?;
        gone(a, "links")
    })
}
#[test]
fn settings_storage_and_proxy_lifecycle() -> Result<(), String> {
    demo(900., |a| {
        a.press_key("mod+,")?;
        click(a, "theme-dark")?;
        assert_checked(a, "theme-dark", Checked::True)?;
        a.press("storage")?;
        a.wait_for("缓存 · 0 B")?;
        a.press("parallel-downloads-6")?;
        assert_pressed(a, "parallel-downloads-6", Checked::True)?;
        a.press("parallel-downloads-1")?;
        assert_pressed(a, "parallel-downloads-1", Checked::True)?;
        assert_pressed(a, "parallel-downloads-6", Checked::False)?;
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
        a.wait_for("id:proxy-1 >> 42 ms")?;
        assert_checked(a, "ProxyToggle-1", Checked::False)?;
        a.press("ProxyToggle-1")?;
        a.wait_for("id:proxy-1 >> 已启用")?;
        assert_checked(a, "ProxyToggle-1", Checked::True)?;
        a.press("添加代理")?;
        a.press("MTProto")?;
        a.press("保存并启用")?;
        a.wait_for("MTProto 代理必须填写 Secret")?;
        a.press("HTTP")?;
        a.clear("proxy-field-1")?;
        a.type_text("proxy-field-1", "8080")?;
        a.press("保存并启用")?;
        a.wait_for("id:proxy-2 >> HTTP")?;
        a.wait_for("id:proxy-2 >> 127.0.0.1:8080")?;
        a.wait_for("id:proxy-2 >> 已启用")?;
        assert_checked(a, "ProxyToggle-2", Checked::True)?;
        a.press("全部停用")?;
        gone(a, "已启用")?;
        assert_checked(a, "ProxyToggle-1", Checked::False)?;
        assert_checked(a, "ProxyToggle-2", Checked::False)?;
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
fn tgs_inline_picker_preview_and_focus_release() -> Result<(), String> {
    let tgs = teleaf_core::animation::tgs_fixture();
    sticker_surfaces("stickerFormatTgs", &tgs.path)
}

#[test]
fn webm_inline_picker_preview_and_focus_release() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cached.dat");
    std::fs::write(
        &path,
        include_bytes!("../../../teleaf-core/src/animation/alpha.webm"),
    )
    .unwrap();
    sticker_surfaces("stickerFormatWebm", &path)
}

fn sticker_surfaces(format: &str, path: &std::path::Path) -> Result<(), String> {
    demo_at(1100., 1250., |a| {
        let sticker = json!({"format":{"@type":format},"set_id":"1700","width":512,"height":512,"emoji":"🔴","sticker":{"id":704,"size":512,"local":{"path":path,"is_downloading_completed":true}}});
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        a.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":700,"chat_id":1,"content":{"@type":"messageSticker","sticker":sticker}}}))?;
        a.wait_for("thumbnail-700")?;
        assert!(!a.shows("inline-native-700"));
        let before = a.screen().id("thumbnail-700")?;
        let state = snapshot(a)?;
        a.wait(Duration::from_millis(350))?;
        assert_ne!(state, snapshot(a)?);
        assert_eq!(before, a.screen().id("thumbnail-700")?);
        a.press("preview-700")?;
        a.wait_for("preview-pixels")?;
        a.press("toggle-anim")?;
        a.wait_for("Space 继续")?;
        a.press("close-preview")?;
        a.wait_for("thumbnail-700")?;
        a.press("emoji")?;
        a.press("id:picker >> 贴纸")?;
        a.wait_for("tile-100")?;
        a.send_host_event(
            "fixture",
            json!({"@type":"stickers","@extra":"recent-stickers","stickers":[sticker]}),
        )?;
        a.wait_for("tile-animation-704")?;
        a.set_environment("inactive", |e| e.lifecycle = Lifecycle::Inactive)?;
        gone(a, "tile-animation-704")?;
        gone(a, "thumbnail-700")?;
        a.set_environment("active", |e| e.lifecycle = Lifecycle::Active)?;
        a.wait_for("tile-animation-704")?;
        a.press("close-picker")?;
        gone(a, "tile-animation-704")?;
        a.wait_for("thumbnail-700")?;
        a.send_host_event("fixture",json!({"@type":"updateDeleteMessages","chat_id":1,"message_ids":[700],"from_cache":false}))?;
        gone(a, "thumbnail-700")?;
        Ok(())
    })
}

#[test]
fn daily_picker_hover_animates_only_visible_tile_without_remounting_poster() -> Result<(), String> {
    demo_at(1150., 1000., |a| {
        let gif = teleaf_core::animation::gif_fixture();
        let dir = tempfile::tempdir().unwrap();
        let thumb = dir.path().join("thumb.png");
        ::image::RgbImage::new(16, 16).save(&thumb).unwrap();
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        a.press("emoji")?;
        a.press("id:picker >> 贴纸")?;
        a.wait_for("tile-100")?;
        let first = a.screen().id("tile-100")?;
        a.send_host_event("fixture",json!({"@type":"updateFile","file":{"id":888,"local":{"is_downloading_active":true,"downloaded_size":1000}}}))?;
        a.wait(Duration::from_millis(100))?;
        assert_eq!(first, a.screen().id("tile-100")?);
        a.press("GIF")?;
        let items:Vec<_>=(1..=2).map(|i| json!({"width":24,"height":12,"duration":2,"mime_type":"image/gif","thumbnail":{"format":{"@type":"thumbnailFormatJpeg"},"file":{"id":500+i,"local":{"is_downloading_completed":true,"path":thumb}}},"animation":{"id":600+i,"size":1000,"local":{"is_downloading_completed":false}}})).collect();
        a.send_host_event(
            "fixture",
            json!({"@type":"animations","@extra":"saved-animations","animations":items}),
        )?;
        a.wait_for("tile-502")?;
        let poster = a.screen().id("tile-502")?;
        for id in [601, 602] {
            a.send_host_event("fixture",json!({"@type":"updateFile","file":{"id":id,"local":{"is_downloading_completed":true,"path":gif.path}}}))?;
        }
        a.wait_for("tile-animation-601")?;
        a.hover("sticker-1")?;
        a.wait_for("tile-animation-602")?;
        gone(a, "tile-animation-601")?;
        assert_eq!(poster, a.screen().id("tile-502")?);
        let before = snapshot(a)?;
        a.wait(Duration::from_millis(450))?;
        assert_ne!(snapshot(a)?, before);
        a.press("id:picker >> 贴纸")?;
        gone(a, "tile-animation-602")?;
        a.wait_for("tile-100")
    })
}

#[test]
fn sticker_pack_renders_builtin_posters_without_static_thumbnails() -> Result<(), String> {
    let tgs = teleaf_core::animation::tgs_fixture();
    let dir = tempfile::tempdir().unwrap();
    let webm = dir.path().join("cache.dat");
    std::fs::write(
        &webm,
        include_bytes!("../../../teleaf-core/src/animation/alpha.webm"),
    )
    .unwrap();
    demo_at(1000., 800., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        a.press("emoji")?;
        a.press("id:picker >> 贴纸")?;
        click(a, "演示贴纸包")?;
        a.wait_for("tile-100")?;
        click(a, "查看贴纸包")?;
        a.wait_for("pack-pixels-100")?;
        let animated = |id, format: &str, path: &std::path::Path| json!({"format":{"@type":format},"emoji":"🔴","sticker":{"id":id,"size":512,"local":{"path":path,"is_downloading_completed":true}}});
        a.send_host_event("fixture",json!({"@type":"stickerSet","id":"1001","stickers":[animated(830,"stickerFormatTgs",&tgs.path),animated(831,"stickerFormatWebm",&webm)]}))?;
        a.wait_for("pack-pixels-830")?;
        a.wait_for("pack-pixels-831")?;
        a.hover("pack-sticker-1")?;
        a.wait_for("tile-animation-831")?;
        a.press_key("escape")?;
        gone(a, "sticker-pack")?;
        gone(a, "tile-animation-831")
    })
}

#[test]
fn sticker_pack_from_message_shows_uninstalled_grid_not_emoji_actions() -> Result<(), String> {
    demo_at(1000., 850., |a| {
        a.press("chat-1")?;
        a.wait_for("message-5")?;
        a.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"chat_id":1,"id":746,"content":{"@type":"messageSticker","sticker":{"set_id":"490","width":256,"height":256,"emoji":"😊","sticker":{"id":970},"format":{"@type":"stickerFormatWebp"}}}}}))?;
        a.wait_for("bubble-746")?;
        a.right_click("bubble-746")?;
        click(a, "menu-StickerPack")?;
        a.wait_for("pack-pixels-100")?;
        a.wait_for("添加贴纸包")?;
        assert!(!a.shows("choice-0") && !a.shows("pack-pixels-141"));
        a.scroll("pack-grid", px(1200.))?;
        a.wait_for("pack-pixels-141")?;
        gone(a, "pack-pixels-100")?;
        click(a, "pack-sticker-41")?;
        a.wait_for("pack-zoom-141")?;
        assert!(!a.shows("pack-toggle"));
        click(a, "pack-back")?;
        click(a, "pack-toggle")?;
        gone(a, "sticker-pack")?;
        gone(a, "pack-pixels-141")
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
        a.wait_for("id:reaction-5-0 >> 🔥 1")?;
        assert_pressed(a, "reaction-5-0", Checked::True)?;
        a.press("emoji")?;
        a.press("id:picker >> 贴纸")?;
        a.wait_for("tile-100")?;
        let first = a.screen().id("tile-100")?;
        a.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"chat_id":1,"id":750,"content":{"@type":"messageText","text":{"text":"unrelated update"}}}}))?;
        a.wait_for("message-750")?;
        assert_eq!(
            a.screen().id("tile-100")?,
            first,
            "unrelated update remounted sticker"
        );
        click(a, "收藏")?;
        a.press("GIF")?;
        a.type_text("sticker-query", "hello")?;
        a.press("sticker-search")?;
        a.wait_for("sticker-0")?;
        a.press("演示贴纸包")?;
        click(a, "查看贴纸包")?;
        a.wait_for("pack-pixels-100")?;
        gone(a, "choice-1")?;
        click(a, "pack-sticker-2")?;
        click(a, "pack-expanded")?;
        gone(a, "pack-expanded")?;
        click(a, "移除贴纸包")?;
        click(a, "attach")?;
        click(a, "queue")?;
        click(a, "enter-path")?;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("nsh.json");
        a.type_text("path", path.to_str().unwrap())?;
        a.press("加入")?;
        a.wait_for("nsh.json")?;
        a.press("照片压缩")?;
        a.press("剧透")?;
        assert_pressed(a, "label:剧透", Checked::True)?;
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
            a.press("paste-attachment")?;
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
        a.wait_for("id:vote-110-1 >> Second")?;
        assert_checked(a, "vote-110-0", Checked::True)?;
        assert_checked(a, "vote-110-1", Checked::True)?;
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
        a.wait_for("已选 1")?;
        a.press("select-tile-114")?;
        a.wait_for("已选 2")?;
        assert!(!a.shows("viewer"));
        a.press("select-tile-115")?;
        a.wait_for("已选 1")?;
        a.send_host_event("fixture",json!({"@type":"updateDeleteMessages","chat_id":1,"message_ids":[114],"from_cache":false}))?;
        gone(a, "batch")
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

#[test]
fn voice_playback_failure_only_offers_external_open_with_permission() -> Result<(), String> {
    use nsh_core::audio::{AudioBackend, AudioCommand, AudioError, AudioEvent, AudioSink};
    struct Unsupported;
    impl AudioBackend for Unsupported {
        fn command(&self, command: AudioCommand, events: &AudioSink) {
            if matches!(command, AudioCommand::Resume { .. }) {
                events.send(AudioEvent::Failed {
                    error: AudioError::NotSupported,
                    message: "missing codec".into(),
                });
            }
        }
    }
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<DemoRoot>());
    cfg.audio = Some(std::sync::Arc::new(Unsupported));
    cfg.viewport = Size::new(px(1100.), px(1550.));
    let mut app = Headless::start(cfg).unwrap();
    click(&mut app, "chat-1")?;
    app.wait_for("message-5")?;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unsupported.ogg");
    std::fs::write(&path, []).unwrap();
    for (id, allowed) in [(413, false), (414, true)] {
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewMessage","message":{
            "id":id,"chat_id":1,"can_be_saved":allowed,
            "content":{"@type":"messageVoiceNote","voice_note":{"duration":38,
            "voice":{"id":id+100,"local":{"path":path,"is_downloading_completed":true}}}}}}),
        )?;
        click(&mut app, &format!("voice-toggle-{id}"))?;
        app.wait_for("系统无法播放此语音")?;
        app.settle();
        assert_eq!(app.shows("系统打开"), allowed);
    }
    Ok(())
}

#[test]
fn voice_playback_is_explicit_exclusive_and_scoped_to_the_chat() -> Result<(), String> {
    demo_at(1100., 1550., |app| {
        let dir = tempfile::tempdir().unwrap();
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        for id in [411, 412] {
            // NSH's fake speaker records commands and models a 60 second stream.
            let path = dir.path().join(format!("{id}.ogg"));
            std::fs::write(&path, []).unwrap();
            app.send_host_event(
                "fixture",
                json!({"@type":"updateNewMessage","message":{
                "id":id,"chat_id":1,"can_be_saved":false,
                "content":{"@type":"messageVoiceNote","voice_note":{"duration":58,
                "voice":{"id":id+100,"local":{"path":path,"is_downloading_completed":true}}}}}}),
            )?;
            app.wait_for(&format!("voice-toggle-{id}"))?;
        }
        assert!(app.audio_calls().is_empty());
        click(app, "voice-toggle-411")?;
        app.wait_for("0:00 / 1:00")?;
        let before = app.screen().id("voice-seek-411")?;
        app.press("voice-toggle-411")?;
        app.settle();
        assert_eq!(app.audio_calls().last().unwrap().command, "pause");
        app.press("voice-seek-411")?;
        app.settle();
        let seek = app.audio_calls().pop().unwrap();
        assert_eq!(seek.command, "seek");
        assert!((29..=31).contains(&seek.position.unwrap().as_secs()));
        assert_eq!(before, app.screen().id("voice-seek-411")?);
        app.press("voice-toggle-411")?;
        app.settle();
        app.press("voice-toggle-412")?;
        app.settle();
        let calls = app.audio_calls();
        assert_eq!(
            calls.iter().map(|c| c.command).collect::<Vec<_>>(),
            [
                "open", "resume", "pause", "seek", "resume", "close", "open", "resume"
            ]
        );
        app.end_audio()?;
        app.settle();
        assert_eq!(app.audio_calls().last().unwrap().command, "close");
        app.press("voice-toggle-412")?;
        app.wait_for("0:00 / 1:00")?;
        app.set_environment("inactive", |e| e.lifecycle = Lifecycle::Inactive)?;
        app.settle();
        assert_eq!(app.audio_calls().last().unwrap().command, "close");
        app.set_environment("active", |e| e.lifecycle = Lifecycle::Active)?;
        app.settle();
        assert_eq!(app.audio_calls().last().unwrap().command, "close");
        app.press("voice-toggle-411")?;
        app.wait_for("0:00 / 1:00")?;
        app.press("chat-2")?;
        app.wait_for("转发自 项目公告")?;
        assert_eq!(app.audio_calls().last().unwrap().command, "close");
        Ok(())
    })
}

#[test]
fn animation_native_mp4_pauses_and_unmounts_on_page_change() -> Result<(), String> {
    demo_at(1100., 1500., |app| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cached.mp4");
        // Native MP4 always goes straight to the system surface. Headless
        // checks mounting, not OS codecs.
        std::fs::write(
            &path,
            [
                0, 0, 0, 16, 102, 116, 121, 112, 105, 115, 111, 109, 0, 0, 0, 0,
            ],
        )
        .unwrap();
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":311,"chat_id":1,
            "content":{"@type":"messageAnimation","has_spoiler":true,"animation":{"mime_type":"video/mp4","animation":{"id":943,"local":{"is_downloading_completed":true,"path":path}}}}}}))?;
        app.wait_for("media-spoiler-311")?;
        assert!(!app.shows("native-animation"));
        assert!(!app.shows("inline-native-311"));
        app.press("media-spoiler-311")?;
        app.wait_for("preview-311")?;
        app.wait_for("inline-native-311")?;
        app.press("preview-311")?;
        gone(app, "inline-native-311")?;
        app.wait_for("native-animation")?;
        let before = app.screen().id("native-animation")?;
        app.press("toggle-anim")?;
        app.wait_for("Space 继续")?;
        app.press_key("space")?;
        app.wait_for("Space 暂停")?;
        assert_eq!(before, app.screen().id("native-animation")?);
        app.set_environment("inactive", |e| e.lifecycle = Lifecycle::Inactive)?;
        gone(app, "native-animation")?;
        app.set_environment("active", |e| e.lifecycle = Lifecycle::Active)?;
        app.wait_for("native-animation")?;
        app.press("preview-prev")?;
        gone(app, "native-animation")?;
        app.press("preview-next")?;
        app.wait_for("native-animation")?;
        app.press("close-preview")?;
        gone(app, "native-animation")?;
        gone(app, "viewer")?;
        app.press("preview-311")?;
        app.wait_for("native-animation")?;
        app.send_host_event("fixture", json!({"@type":"updateMessageContent","chat_id":1,"message_id":311,
            "new_content":{"@type":"messageAnimation","has_spoiler":true,"animation":{"mime_type":"video/mp4",
            "animation":{"id":943,"local":{"is_downloading_completed":true,"path":path}}}}}))?;
        app.wait_for("media-spoiler-311")?;
        gone(app, "native-animation")?;
        gone(app, "viewer")
    })
}

#[test]
fn media_frames_and_video_progress_keep_visible_nodes_mounted() -> Result<(), String> {
    demo_at(1100., 1900., |app| {
        let dir = tempfile::tempdir().unwrap();
        let poster = dir.path().join("cover.png");
        ::image::RgbImage::new(160, 90).save(&poster).unwrap();
        let gif = teleaf_core::animation::gif_fixture();
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        let local = |id| json!({"id":id,"local":{"is_downloading_completed":true,"path":poster}});
        for id in 100..=104 {
            let content = match id {
                103 => {
                    json!({"@type":"messageAnimation","animation":{"width":24,"height":12,"mime_type":"image/gif",
                    "animation":{"id":843,"local":{"path":gif.path,"is_downloading_completed":true}}}})
                }
                104 => {
                    json!({"@type":"messageVideo","video":{"duration":68,"width":160,"height":90,
                    "thumbnail":{"file":local(907)},"video":{"id":908,"size":3000}}})
                }
                _ => {
                    json!({"@type":"messagePhoto","photo":{"sizes":[{"width":160,"height":90,"photo":local(id+500)}]}})
                }
            };
            app.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":id,"chat_id":1,"content":content}}))?;
        }
        let ids = [
            "thumbnail-100",
            "thumbnail-101",
            "thumbnail-102",
            "thumbnail-103",
            "thumbnail-104",
        ];
        for name in ids {
            app.wait_for(name)?;
        }
        app.wait(Duration::from_millis(400))?;
        let before = ids.map(|name| app.screen().id(name).unwrap());
        let before_ticks = snapshot(app)?;
        app.wait(Duration::from_millis(550))?;
        assert_ne!(before_ticks, snapshot(app)?, "GIF should advance");
        assert_eq!(before, ids.map(|name| app.screen().id(name).unwrap()));
        app.send_host_event("fixture",json!({"@type":"updateFile","file":{"id":908,"size":3000,"local":{"is_downloading_active":true,"downloaded_size":1500}}}))?;
        app.wait_for("download-progress")?;
        assert_eq!(before, ids.map(|name| app.screen().id(name).unwrap()));
        let path = dir.path().join("test.mp4");
        app.send_host_event("fixture",json!({"@type":"updateFile","file":{"id":908,"size":3000,"local":{"is_downloading_completed":true,"path":path,"downloaded_size":3000}}}))?;
        gone(app, "download-progress")?;
        app.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":105,"chat_id":1,"content":{"@type":"messageText","text":{"text":"next"}}}}))?;
        app.wait_for("message-105")?;
        assert_eq!(before, ids.map(|name| app.screen().id(name).unwrap()));
        app.press("video-control-104")?;
        app.wait_for("video-player")?;
        app.press("close-video")?;
        gone(app, "video-player")?;
        app.press("video-control-104")?;
        app.wait_for("video-player")?;
        // An edit can change the file without changing the message ID or
        // even the local cache path. Never keep playing the old attachment.
        app.send_host_event(
            "fixture",
            json!({"@type":"updateMessageContent","chat_id":1,"message_id":104,
            "new_content":{"@type":"messageVideo","video":{"duration":12,"video":{"id":909,
            "local":{"is_downloading_completed":true,"path":path}}}}}),
        )?;
        gone(app, "video-player")
    })
}

#[test]
fn rich_blocks_spoilers_and_composer_preview() -> Result<(), String> {
    demo_at(1080., 1300., |app| {
        app.press("chat-1")?;
        app.wait_for("bubble-5")?;
        let draft = "开头😀 **粗体**\n>> 第一行\n>> 第二行\n>> 第三行\n>> 第四行\n```rust\nlet n = 1;\n```\n||不可见原文||";
        let formatted = teleaf_core::markdown::formatted_text(draft);
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewMessage","message":{"id":106,"chat_id":1,
            "content":{"@type":"messageText","text":formatted}}}),
        )?;
        app.wait_for("quote-106-1")?;
        app.wait_for("code-106-2")?;
        app.wait_for("copy-code-106-2")?;
        app.wait_for("rust")?;
        app.wait_for("let n = 1;")?;
        assert!(!app.shows("不可见原文"));
        click(app, "bubble-106")?;
        app.press_key("shift+v")?;
        app.wait_for("已选 1")?;
        app.press_key("space")?;
        app.wait_for("已选 0")?;
        assert!(snapshot(app)?.contains("selected=Some(106) multi=0"));
        assert!(!app.shows("不可见原文"));
        app.press_key("escape")?;
        gone(app, "batch")?;
        assert!(!app.shows("不可见原文"));
        click(app, "expand-quote-106-1")?;
        app.wait_for("收起引用")?;
        click(app, "expand-quote-106-1")?;
        app.wait_for("展开引用")?;
        app.type_text("composer", "__草稿😀__")?;
        click(app, "format-toggle")?;
        app.wait_for("format-preview")?;
        app.wait_for("fmt-fold")?;
        app.press("fmt-bold")?;
        let text = app.screen().input_text("composer")?.unwrap_or("");
        assert!(text.contains("****") && text.contains("草稿😀"), "{text}");
        app.press("format-toggle")?;
        gone(app, "format-preview")
    })
}

#[test]
fn rich_text_send_edit_and_caption() -> Result<(), String> {
    demo(1060., |app| {
        app.press("chat-1")?;
        app.wait_for("bubble-5")?;
        let draft = ">> **日常** __下划线__";
        app.type_text("composer", draft)?;
        app.press("send")?;
        app.wait_for("展开引用")?;
        app.type_text("composer", "x")?;
        app.clear("composer")?;
        app.press_key("up")?;
        app.wait_for("context")?;
        assert_eq!(app.screen().input_text("composer")?, Some(draft));
        app.press_key("escape")?;
        let formatted = teleaf_core::markdown::formatted_text("前缀😀\n```sh\necho ok\n```");
        app.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":2020,"chat_id":1,
            "content":{"@type":"messagePhoto","photo":{"sizes":[{"photo":{"id":3001},"width":100,"height":100}]},"caption":formatted}}}))?;
        app.wait_for("copy-code-2020-0")?;
        app.wait_for("echo ok")
    })
}

#[test]
fn media_spoilers_hide_only_the_covered_album_member_and_video() -> Result<(), String> {
    demo_at(1100., 1600., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.png");
        ::image::RgbImage::new(80, 80).save(&path).unwrap();
        let file = json!({"id":981,"local":{"is_downloading_completed":true,"path":path}});
        for id in 300..=301 {
            app.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":id,"chat_id":1,"media_album_id":"42",
              "content":{"@type":"messagePhoto","has_spoiler":id==301,"photo":{"sizes":[{"width":80,"height":80,"photo":file}]}}}}))?;
        }
        app.wait_for("album-300")?;
        app.wait_for("thumbnail-300")?;
        app.wait_for("media-spoiler-301")?;
        assert!(!app.shows("thumbnail-301"));
        app.press("media-spoiler-301")?;
        app.wait_for("thumbnail-301")?;
        app.press("隐藏剧透")?;
        app.wait_for("media-spoiler-301")?;
        gone(app, "thumbnail-301")?;
        app.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":302,"chat_id":1,
            "content":{"@type":"messageVideo","has_spoiler":true,"video":{"thumbnail":{"file":file},"video":{"id":994}}}}}))?;
        app.wait_for("media-spoiler-302")?;
        assert!(!app.shows("video-control-302"));
        app.press("media-spoiler-302")?;
        app.wait_for("video-control-302")?;
        let caption = teleaf_core::markdown::formatted_text("公开 ||未揭示的说明||");
        app.send_host_event("fixture",json!({"@type":"updateNewMessage","message":{"id":303,"chat_id":1,
            "content":{"@type":"messagePhoto","has_spoiler":true,"caption":caption,"photo":{"sizes":[{"width":80,"height":80,"photo":file}]}}}}))?;
        app.wait_for("media-spoiler-303")?;
        app.press("media-spoiler-303")?;
        app.wait_for("thumbnail-303")?;
        app.press("preview-303")?;
        app.wait_for("viewer-caption")?;
        assert!(
            !app.screen()
                .texts()
                .iter()
                .any(|t| t.contains("未揭示的说明"))
        );
        Ok(())
    })
}

#[test]
fn rich_custom_emoji_uses_a_visible_static_thumbnail() -> Result<(), String> {
    demo(1000., |app| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("emoji.png");
        ::image::RgbaImage::new(48, 48).save(&path).unwrap();
        app.press("chat-1")?;
        app.wait_for("bubble-5")?;
        let formatted = teleaf_core::markdown::formatted_text("前[🌱](tg://emoji?id=913)后");
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewMessage","message":{"id":307,"chat_id":1,
            "content":{"@type":"messageText","text":formatted}}}),
        )?;
        app.wait_for("body-307")?;
        app.send_host_event("fixture",json!({"@type":"stickers","@extra":"custom-emoji-stickers",
            "stickers":[{"emoji":"🌱","full_type":{"custom_emoji_id":"913"},
            "thumbnail":{"file":{"id":945,"local":{"is_downloading_completed":true,"path":path}}}}]}))?;
        app.wait_for("custom-emoji-913")
    })
}

#[test]
fn viewer_shortcuts_work_while_composer_focused_and_escape_does_not_double_dismiss()
-> Result<(), String> {
    demo(1120., |app| {
        app.press("chat-1")?;
        app.wait_for("preview-2")?;
        // Focus composer and open chat info underneath before opening media viewer.
        app.type_text("composer", "keep")?;
        app.press("details-open")?;
        app.wait_for("details")?;
        app.press("preview-2")?;
        app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
        // Viewer keys must work even if composer kept focus underneath.
        app.press_key("plus")?;
        app.wait_for("150%")?;
        app.press_key("-")?;
        app.wait_for("100%")?;
        app.press_key("right")?;
        app.wait_for("2 / 2")?;
        app.press_key("left")?;
        app.wait_for("1 / 2")?;
        // Single Escape closes ONLY the viewer, leaving chat info & draft intact.
        app.press_key("escape")?;
        gone(app, "viewer")?;
        app.wait_for("会话详情")?;
        assert!(app.screen().layout("details")?.is_some());
        assert_eq!(app.screen().input_text("composer")?, Some("keep"));
        Ok(())
    })
}

#[test]
fn chat_info_confirms_destructive_actions_and_copies_username() -> Result<(), String> {
    demo(1120., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.press("details-open")?;
        app.wait_for("details")?;
        click(app, "copy-username")?;
        app.wait_for("已复制 @teleaf_product")?;
        assert_eq!(app.screen().clipboard(), Some("@teleaf_product"));
        // Switch to a private chat (chat-2) and confirm Block asks for inline confirmation.
        app.press("chat-2")?;
        app.wait_for("block-user")?;
        click(app, "block-user")?;
        app.wait_for("confirm-block")?;
        assert!(app.screen().layout("confirm-block-ok")?.is_some());
        app.press("取消")?;
        gone(app, "confirm-block")?;
        // Switch to chat-3, attach a supergroup peer, and confirm Leave asks for inline confirmation.
        app.press("chat-3")?;
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewChat","chat":{"id":3,"title":"设计讨论","type":{"@type":"chatTypeSupergroup","supergroup_id":301,"is_channel":false},"positions":[{"list":{"@type":"chatListMain"},"order":"10"}]}}),
        )?;
        app.wait_for("leave-chat")?;
        click(app, "leave-chat")?;
        app.wait_for("confirm-leave")?;
        assert!(app.screen().layout("confirm-leave-ok")?.is_some());
        app.press("取消")?;
        gone(app, "confirm-leave")?;
        Ok(())
    })
}

#[test]
fn forward_modal_keyboard_nav_and_empty_state_and_startup_error_retry() -> Result<(), String> {
    demo(1120., |app| {
        app.press("chat-1")?;
        app.wait_for("bubble-5")?;
        app.press("multi")?;
        app.wait_for("已选 0")?;
        click(app, "bubble-5")?;
        app.wait_for("已选 1")?;
        app.press("batch-forward")?;
        app.wait_for("forward-query")?;
        app.press_key("down")?;
        app.wait_for("forward-confirm")?;
        app.type_text("forward-query", "不存在的会话名称xyz")?;
        app.wait_for("没有匹配的会话")?;
        assert!(!app.shows("forward-confirm") && !app.shows("forward-open"));
        app.press_key("escape")?;
        gone(app, "forward")?;
        Ok(())
    })?;

    #[component]
    fn StartupErrorRoot() -> impl IntoElement {
        let retries = signal(0u32);
        dynamic(move || {
            let n = retries.get();
            if n == 0 {
                views::startup_error("会话锁已被占用".into(), move || {
                    retries.update(|v| *v += 1)
                })
            } else {
                view()
                    .test_id("recovered")
                    .child(text("已恢复"))
                    .into_element()
            }
        })
    }

    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<StartupErrorRoot>());
    cfg.viewport = Size::new(px(600.), px(520.));
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for("startup-error")?;
    app.wait_for("会话锁已被占用")?;
    app.press("startup-retry")?;
    app.wait_for("recovered")
}

#[test]
fn failed_outbox_navigates_and_requires_explicit_restore_or_discard() -> Result<(), String> {
    demo(1100., |app| {
        click(app, "chat-1")?;
        app.wait_for("message-5")?;
        for text in ["do not show", "recover this"] {
            app.send_host_event(
                "fixture",
                json!({"@type":"failedDraft","chat_id":2,"text":text}),
            )?;
        }
        click(app, "outbox-toggle")?;
        app.wait_for("outbox-review-1")?;
        assert!(
            !app.screen()
                .texts()
                .iter()
                .any(|t| t.contains("do not show"))
        );
        click(app, "outbox-discard-0")?;
        click(app, "outbox-confirm")?;
        gone(app, "outbox-review-1")?;
        click(app, "outbox-review-0")?;
        app.wait_for("recover-draft")?;
        assert!(snapshot(app)?.contains("draft=0 "));
        click(app, "recover-draft")?;
        gone(app, "outbox-toggle")?;
        assert!(snapshot(app)?.contains("draft=12 "));
        Ok(())
    })
}

#[test]
fn shared_grid_only_mounts_visible_revealed_photos_and_opens_history() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.png");
    ::image::RgbaImage::from_pixel(32, 20, ::image::Rgba([40, 105, 207, 255]))
        .save(&path)
        .unwrap();
    demo_at(1150., 1150., |app| {
        click(app, "chat-1")?;
        app.wait_for("message-5")?;
        click(app, "details-open")?;
        click(app, "info-media-Photo")?;
        app.wait_for("info-photo-2")?;
        let messages: Vec<_> = (800..850)
            .map(|id| {
                json!({"id":id,"chat_id":1,"content":{
            "@type":"messagePhoto","has_spoiler":id==800,"photo":{"sizes":[{"width":32,"height":20,
            "photo":{"id":id,"local":{"path":path,"is_downloading_completed":true}}}]}}})
            })
            .collect();
        app.send_host_event(
            "fixture",
            json!({"@type":"foundChatMessages","messages":messages}),
        )?;
        app.wait_for("info-hidden-800")?;
        app.wait_for("info-pixels-801")?;
        assert!(!app.shows("info-pixels-800") && !app.shows("info-photo-849"));
        click(app, "info-photo-801")?;
        app.wait_for("close-preview")?;
        assert!(snapshot(app)?.contains("selected=Some(5)"));
        click(app, "close-preview")?;
        click(app, "info-photo-800")?;
        gone(app, "info-hidden-800")?;
        app.wait_for("info-pixels-800")?;
        assert!(!app.shows("close-preview"));
        app.scroll("info-media-grid", px(1700.))?;
        app.wait_for("info-pixels-849")?;
        gone(app, "info-pixels-800")?;
        Ok(())
    })
}

#[test]
fn shared_file_list_scrolls_past_twenty_four() -> Result<(), String> {
    demo_at(1150., 1150., |app| {
        click(app, "chat-1")?;
        app.wait_for("message-5")?;
        click(app, "details-open")?;
        click(app, "info-media-Document")?;
        app.wait_for("暂无内容")?;
        let messages:Vec<_>=(1..=30).map(|id|json!({"id":id+1000,"chat_id":1,"content":{
            "@type":"messageDocument","document":{"file_name":format!("file{id}.pdf"),"document":{"id":id+1000}}}})).collect();
        app.send_host_event(
            "fixture",
            json!({"@type":"foundChatMessages","messages":messages}),
        )?;
        app.wait_for("info-hit-1001")?;
        app.scroll("info-media-list", px(1800.))?;
        app.wait_for("info-hit-1030")
    })
}

#[test]
fn gui_polish_voice_bar_date_picker_inline_mute_and_info_media_tabs() -> Result<(), String> {
    demo_at(1150., 1150., |app| {
        // 1. Chat context menu timed mute uses inline submenu, not a modal dialog.
        app.right_click("chat-1")?;
        app.wait_for("chat-menu-timed-mute")?;
        click(app, "chat-menu-timed-mute")?;
        app.wait_for("chat-mute-submenu")?;
        app.press("静音 1 小时")?;
        gone(app, "chat-mute-submenu")?;
        assert!(!app.shows("choice"));

        // 2. Chat info embeds shared media tabs without opening top search bar, and inline timed mute works.
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.press("details-open")?;
        app.wait_for("info-shared-media")?;
        click(app, "info-media-Photo")?;
        app.wait_for("info-media-grid")?;
        assert!(!app.shows("search"));
        click(app, "info-timed-mute")?;
        app.wait_for("info-mute-choices")?;
        app.press("8 小时")?;
        gone(app, "info-mute-choices")?;

        // 3. Search bar offers visual calendar date-picker popover.
        app.press("find")?;
        app.wait_for("search-date")?;
        click(app, "search-date")?;
        app.wait_for("date-picker")?;
        click(app, "date-jump-confirm")?;
        gone(app, "date-picker")?;
        app.press("dismiss")?;

        // 4. Playing voice mounts sticky top voice mini-bar with toggle & stop controls.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mini.ogg");
        std::fs::write(&path, []).unwrap();
        app.send_host_event(
            "fixture",
            json!({"@type":"updateNewMessage","message":{
                "id":455,"chat_id":1,
                "content":{"@type":"messageVoiceNote","voice_note":{"duration":42,
                "voice":{"id":555,"local":{"path":path,"is_downloading_completed":true}}}}}}),
        )?;
        click(app, "voice-toggle-455")?;
        app.wait_for("voice-bar")?;
        click(app, "voice-bar-toggle")?;
        click(app, "voice-bar-close")?;
        gone(app, "voice-bar")?;
        Ok(())
    })
}
