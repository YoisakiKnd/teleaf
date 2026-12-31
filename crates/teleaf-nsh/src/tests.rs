use super::*;
use nsh_core::{Checked, platform::Lifecycle};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use std::{sync::Mutex, time::Duration};
use teleaf_core::CoreDelta as D;

mod dialogs;
mod mobile;
mod parity;
mod prefs;
mod sharing;
mod timeline_ui;

// The core demo worker creates its fixture files under a per-process name.
static DEMO: Mutex<()> = Mutex::new(());

#[component]
fn DemoRoot() -> impl IntoElement {
    demo_body()
}

fn demo_body() -> impl IntoElement {
    let host = host::NativeHost::new(None);
    let paste = host.0.paste.clone();
    on_host_event("paste", move |kind| {
        use teleaf_core::host::ClipboardPayload;
        let payload = match kind.as_str().unwrap() {
            "image" => ClipboardPayload::Image(
                teleaf_core::staging::stage_image(1, 1, &[0, 128, 0, 255]).unwrap(),
            ),
            "files" => ClipboardPayload::Files(vec![
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("nsh.json"),
            ]),
            text => ClipboardPayload::Text(text.into()),
        };
        *paste.lock().unwrap() = Some(payload);
    });
    let b = bridge::CoreBridge::with_host(true, host).unwrap();
    on_host_event("fixture", move |value| {
        b.dispatch(teleaf_core::Command::DemoFixture(value.clone()))
    });
    let timeline_updates = stored(0usize);
    effect(move || {
        b.watch(D::TIMELINE);
        timeline_updates.with(|n| *n += 1);
    });
    let snapshot = signal(String::new());
    let inspect = move || {
        let state = b.media(|e| {
                format!(
                    "ticks={} timeline={} deadline={} frames={} previews={} visible={} focused={} draft={} history={} search={} selected={:?} multi={} overlay={:?} avatars={} local={:?}",
                    b.ticks.get(),
                    timeline_updates.get(),
                    e.next_deadline().is_some(),
                    e.decoded_images().count(),
                    e.decoded_images().filter(|(k, _)| k.3.preview).count(),
                    e.state().visible_media.len(),
                    e.state().window_focused,
                    e.state().draft.len(),
                    e.state().store.messages.len(),
                    e.state().store.search_results.len(),
                    e.state().selected_message,
                    e.state().multi_select.len(),
                    e.state().active_overlay(),e.avatar_count(),
                    e.decoded_images().find(|(k,_)|k.3.preview && k.0<0).map(|(_,img)|img.get_pixel(0,0)[0])
                )
            });
        snapshot.set(state);
    };
    on_host_event("snapshot", move |_| inspect());
    let probe = view()
        .test_id("snapshot")
        .on_press(inspect)
        .child(text("Inspect"));
    view()
        .flex_1()
        .child(session(b))
        .child(probe)
        .child(text(move || snapshot.get()).text_size(px(10.)))
        .child(
            text(move || b.read(D::COMPOSER, |s| format!("mode={:?}", s.input_mode)))
                .text_size(px(10.)),
        )
}
fn demo(width: f32, test: impl FnOnce(&mut Headless) -> Result<(), String>) -> Result<(), String> {
    demo_at(width, 1050., test)
}
fn demo_at(
    width: f32,
    height: f32,
    test: impl FnOnce(&mut Headless) -> Result<(), String>,
) -> Result<(), String> {
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<DemoRoot>());
    cfg.viewport = Size::new(px(width), px(height));
    cfg.content_culling = true;
    if width >= 720. {
        cfg.environment.os = nsh_core::platform::Os::MacOs;
    }
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for_within("chat-1", Duration::from_secs(12))?;
    app.wait_for("chat-3")?;
    test(&mut app)
}
fn assert_checked(app: &Headless, id: &str, expected: Checked) -> Result<(), String> {
    assert_eq!(
        app.screen().accessibility_state(id)?.checked,
        Some(expected),
        "{id}"
    );
    Ok(())
}

fn assert_pressed(app: &Headless, id: &str, expected: Checked) -> Result<(), String> {
    assert_eq!(
        app.screen().accessibility_state(id)?.pressed,
        Some(expected),
        "{id}"
    );
    Ok(())
}

fn snapshot(app: &mut Headless) -> Result<String, String> {
    app.send_host_event("snapshot", serde_json::Value::Null)?;
    app.settle();
    Ok(app
        .screen()
        .texts()
        .into_iter()
        .find(|s| s.starts_with("ticks="))
        .unwrap()
        .to_owned())
}
#[test]
fn demo_bypasses_login_and_opens_real_history() -> Result<(), String> {
    demo(1024., |app| {
        app.wait_for("产品讨论")?;
        assert!(app.screen().layout("auth")?.is_none());
        app.press("chat-2")?;
        app.wait_for("message-1")?;
        app.wait_for("转发自 项目公告")?;
        app.wait_for("download-progress")?;
        app.wait_for("2 条未读消息")?;
        assert!(!app.screen().texts().iter().any(|t| t.contains("剧透内容")));
        app.press("••••")?;
        app.wait_for("剧透内容")?;
        app.press("剧透内容")?;
        app.wait_for("••••")?;
        app.wait_for("收起")?;
        app.press("收起")?;
        app.wait_for_gone("收起", Duration::from_secs(2))?;
        app.wait_for("下载")?;
        app.press("chat-1")?;
        app.wait_for("图片直接放在这条消息里")?;
        assert!(
            !app.screen()
                .texts()
                .iter()
                .any(|t| t.contains("[图片]") || t.contains("[贴纸]")),
            "GUI timeline must never render TUI media prefixes"
        );
        app.wait_for("message-5")
    })
}
#[test]
fn compose_multiline_reply_and_react() -> Result<(), String> {
    demo(1024., |app| {
        app.press("chat-1")?;
        app.wait_for("bubble-5")?;
        app.hover("bubble-5")?;
        app.wait_for("reply-5")?;
        app.press("reply-5")?;
        app.wait_for("mode=Reply(5)")?;
        app.compose("composer", "ni")?;
        app.compose("composer", "")?;
        app.type_text("composer", "你好")?;
        app.press_key("shift+enter")?;
        app.type_text("composer", "Teleaf")?;
        assert_eq!(app.screen().input_text("composer")?, Some("你好\nTeleaf"));
        app.press("send")?;
        app.wait_for("message-101")?;
        app.wait_for("你好\nTeleaf")?;
        assert_eq!(app.screen().input_text("composer")?, Some(""));
        app.wait_for_gone("context", Duration::from_secs(2))?;
        app.hover("bubble-101")?;
        app.wait_for("react-101")?;
        app.press("react-101")?;
        app.wait_for("id:reaction-101-0 >> ❤️ 1")?;
        assert_pressed(app, "reaction-101-0", Checked::True)?;
        app.press("reaction-101-0")?;
        app.wait_for_gone("reaction-101-0", Duration::from_secs(2))?;
        app.type_text("composer", "submitted")?;
        app.press_key("enter")?;
        app.wait_for("message-102")
    })
}
#[test]
fn responsive_navigation() -> Result<(), String> {
    demo(390., |app| {
        app.press("chat-1")?;
        app.wait_for("back-list")?;
        assert!(app.screen().layout("sidebar")?.is_none());
        app.press("details-open")?;
        app.wait_for("details")?;
        assert!(app.screen().layout("room")?.is_some());
        app.press("back-details")?;
        app.press("back-list")?;
        app.wait_for("sidebar")?;
        assert!(snapshot(app)?.contains("visible=0"));
        app.press("settings-open")?;
        app.wait_for("settings")?;
        app.press("back-settings")?;
        app.wait_for("chat-1")?;
        app.press("chat-1")?;
        app.set_viewport(Size::new(px(720.), px(870.)))?;
        app.wait_for("sidebar")?;
        app.wait_for("room")?;
        app.set_viewport(Size::new(px(1080.), px(870.)))?;
        app.press("details-open")?;
        app.wait_for("details")?;
        app.wait_for("room")?;
        app.wait_for("sidebar")
    })
}
#[test]
fn preview_decodes_zooms_navigates_and_releases() -> Result<(), String> {
    demo(1120., |app| {
        app.press("chat-1")?;
        app.wait_for("preview-2")?;
        app.press("preview-2")?;
        app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
        // The real native modal owns input until it closes.
        assert!(app.screen().layout("preview-pixels")?.is_some());
        app.press("zoom-in")?;
        app.wait_for("150%")?;
        app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
        app.drag(
            "preview-pixels",
            Point::new(px(95.), px(-40.)),
            Default::default(),
        )?;
        app.wait_for_within("panned", Duration::from_secs(10))?;
        // A second zoom must keep the user's pan, not revert to center or
        // flash the loading label while waiting for the next decoded frame.
        app.press("zoom-in")?;
        app.wait_for("200%")?;
        assert!(
            app.screen().layout("preview-placeholder")?.is_some()
                || app.screen().layout("preview-pixels")?.is_some()
        );
        app.wait_for_within("panned", Duration::from_secs(10))?;
        app.press("reset-zoom")?;
        app.wait_for("100%")?;
        app.wait_for_within("centered", Duration::from_secs(10))?;
        app.wheel("viewer-stage", Point::new(px(0.), px(-50.)))?;
        app.wait_for("150%")?;
        app.press_key("right")?;
        app.wait_for("100%")?;
        app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
        app.press_key("left")?;
        app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
        app.press("close-preview")?;
        app.wait_for_gone("viewer", Duration::from_secs(2))?;
        let state = snapshot(app)?;
        assert!(
            state.contains("previews=0") && state.contains("visible=1"),
            "{state}"
        );
        Ok(())
    })
}
#[test]
fn repeated_media_session_returns_to_a_bounded_idle_view() -> Result<(), String> {
    // One owner, engine and worker throughout. Recreating the surface each
    // iteration would hide leaks in the timeline, modal and lifecycle hooks.
    let cycles = std::env::var("TELEAF_SOAK_CYCLES")
        .map(|s| {
            s.parse::<usize>()
                .expect("TELEAF_SOAK_CYCLES must be a count")
        })
        .unwrap_or(3);
    assert!(cycles >= 3);
    demo(1120., |app| {
        let mut baseline = None;
        for n in 1..=cycles {
            app.press("chat-1")?;
            app.wait_for("thumbnail-4")?;
            app.press("preview-2")?;
            app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
            app.press("zoom-in")?;
            app.wait_for("150%")?;
            app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
            app.press("close-preview")?;
            app.wait_for_gone("viewer", Duration::from_secs(2))?;
            app.press("chat-2")?;
            app.wait_for("转发自 项目公告")?;
            app.set_environment("background", |e| e.lifecycle = Lifecycle::Background)?;
            let background = snapshot(app)?;
            assert!(
                background.contains("deadline=false frames=0 previews=0")
                    && background.contains("avatars=0"),
                "cycle {n}: {background}"
            );
            app.set_environment("active", |e| e.lifecycle = Lifecycle::Active)?;
            app.wait_for("转发自 项目公告")?;
            app.settle();
            let nodes = app.screen().layout_nodes().len();
            let initial = *baseline.get_or_insert(nodes);
            assert!(
                nodes <= initial + 8,
                "cycle {n}: mounted {nodes} nodes, initially {initial}"
            );
            if n == 1 || n % 10 == 0 || n == cycles {
                eprintln!("media cycle={n} nodes={nodes} {background}");
            }
        }
        // The private peer in chat-2 has a legitimate one-hour presence
        // expiry. Return to the group to check idle and decoder reactivation.
        app.press("chat-1")?;
        app.wait_for("thumbnail-4")?;
        app.wait(Duration::from_millis(750))?;
        let settled = snapshot(app)?;
        assert!(
            settled.contains("deadline=false")
                && settled.contains("previews=0")
                && settled.contains("focused=true"),
            "{settled}"
        );
        app.wait(Duration::from_millis(350))?;
        assert_eq!(snapshot(app)?, settled);
        Ok(())
    })
}

#[test]
fn background_flushes_draft_and_releases_pixels() -> Result<(), String> {
    demo(1100., |app| {
        app.press("chat-1")?;
        app.wait_for("preview-4")?;
        app.press("preview-4")?;
        app.wait_for("preview-pixels")?;
        app.press("close-preview")?;
        app.type_text("composer", "draft")?;
        let before = snapshot(app)?;
        assert!(
            before.contains("deadline=true") && !before.contains("frames=0"),
            "{before}"
        );
        app.set_environment("background", |e| e.lifecycle = Lifecycle::Background)?;
        let state = snapshot(app)?;
        assert!(
            state.contains("deadline=false frames=0") && state.contains("focused=false draft=5"),
            "{state}"
        );
        app.set_environment("active", |e| e.lifecycle = Lifecycle::Active)?;
        assert!(snapshot(app)?.contains("focused=true draft=5"));
        Ok(())
    })
}
#[test]
fn no_periodic_engine_ticks() -> Result<(), String> {
    demo(900., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.wait(Duration::from_millis(750))?;
        let state = snapshot(app)?;
        assert!(state.contains("deadline=false"), "{state}");
        app.wait(Duration::from_millis(350))?;
        assert_eq!(state, snapshot(app)?);
        app.type_text("composer", "draft")?;
        let changed = snapshot(app)?;
        assert!(changed.contains("draft=5") && changed.contains("deadline=true"));
        // A draft dispatch changes composer/list, not timeline or worker ticks.
        assert_eq!(
            state.split_once("deadline=").unwrap().0,
            changed.split_once("deadline=").unwrap().0
        );
        Ok(())
    })
}

#[test]
fn host_wakes_are_bounded_and_sandbox_is_injected() {
    use teleaf_core::PlatformHost;
    let sandbox = std::env::temp_dir().join("teleaf-test-sandbox");
    let (host, rx) = host::NativeHost::new(Some(sandbox.clone()));
    assert_eq!(host.data_dir().unwrap(), sandbox);
    let wake = host.waker();
    std::thread::spawn(move || {
        for _ in 0..500 {
            wake.wake();
        }
    })
    .join()
    .unwrap();
    assert_eq!(rx.try_recv(), Ok(()));
    assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Empty));
    host.waker().wake();
    assert_eq!(rx.try_recv(), Ok(()));
}

#[test]
fn draft_timer_rearms_and_returns_to_idle() -> Result<(), String> {
    demo(960., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.type_text("composer", "draft")?;
        app.wait(Duration::from_millis(500))?;
        app.type_text("composer", "!")?;
        app.wait(Duration::from_millis(1100))?;
        assert!(snapshot(app)?.contains("deadline=true"));
        app.wait(Duration::from_millis(600))?;
        let after = snapshot(app)?;
        assert!(after.contains("deadline=false"), "{after}");
        assert_eq!(app.screen().input_text("composer")?, Some("draft!"));
        Ok(())
    })
}

#[test]
fn native_file_picker_and_silent_send() -> Result<(), String> {
    demo(900., |app| {
        app.press("chat-1")?;
        app.wait_for("message-5")?;
        app.right_click("send")?;
        app.on_pick_paths(vec![
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("nsh.json"),
        ])?;
        app.press("attach")?;
        app.press("附件")?;
        app.wait_for("nsh.json")?;
        app.press("发送附件")?;
        app.wait_for("[演示附件] nsh.json")?;
        app.press("emoji")?;
        app.press("id:picker >> 贴纸")?;
        app.wait_for("sticker-0")?;
        app.press("sticker-0")?;
        app.wait_for("[演示贴纸] 👋")?;
        app.press("close-picker")?;
        app.wait_for_gone("picker", Duration::from_secs(2))
    })
}

#[test]
fn folders_follow_width_and_keep_the_selected_tab_visible() -> Result<(), String> {
    demo(920., |app| {
        app.press("chat-1")?;
        app.wait_for("composer")?;
        for width in [920., 1440., 720., 1000.] {
            app.set_viewport(Size::new(px(width), px(780.)))?;
            let strip = app.screen().layout("folder-strip")?.unwrap().bounds;
            let mut right = strip.origin.x;
            for i in 0..4 {
                let tab = app.screen().layout(&format!("folder-{i}"))?.unwrap().bounds;
                assert!((tab.origin.x - right - px(4.)).0.abs() < 1.1);
                assert!((tab.size.width.0 - (strip.size.width.0 - 20.) / 4.).abs() < 2.);
                right = tab.right();
            }
            assert!((strip.right() - right - px(4.)).0.abs() < 1.1);
        }
        app.send_host_event(
            "fixture",
            serde_json::json!({
                "@type":"updateChatFolders", "main_chat_list_position":0,
                "chat_folders": (1..=9).map(|id| serde_json::json!({
                    "id":id, "title":format!("长分组名称 {id}")
                })).collect::<Vec<_>>()
            }),
        )?;
        app.press_key("ctrl+shift+tab")?;
        app.wait_for("chat-4")?;
        for width in [1000., 720., 1200.] {
            app.set_viewport(Size::new(px(width), px(780.)))?;
            let strip = app.screen().layout("folder-strip")?.unwrap().bounds;
            let last = app.screen().layout("folder-10")?.unwrap();
            assert!(
                last.bounds.origin.x >= strip.origin.x && last.bounds.right() <= strip.right(),
                "{strip:?} {last:?}"
            );
        }
        app.press_key("ctrl+tab")?;
        app.wait_for("chat-1")?;
        assert!(app.screen().layout("folder-0")?.unwrap().bounds.origin.x >= px(0.));
        Ok(())
    })
}

#[test]
fn typing_keeps_sidebar_controls_and_updates_just_the_preview() -> Result<(), String> {
    demo(1024., |app| {
        app.press("chat-1")?;
        app.wait_for("thumbnail-2")?;
        let controls = ["folder-0", "chat-1", "chat-2", "send", "room-title"];
        let before = controls.map(|name| app.screen().id(name).unwrap());
        app.type_text("composer", "键入一条草稿")?;
        app.wait_for("草稿：")?;
        assert!(app.screen().texts().contains(&"键入一条草稿"));
        let after = controls.map(|name| app.screen().id(name).unwrap());
        assert_eq!(before, after);
        app.send_host_event(
            "fixture",
            serde_json::json!({"@type":"updateNewChat","chat":{
                "id":22, "title":"新会话", "positions":[{"list":{"@type":"chatListMain"},"order":1}]
            }}),
        )?;
        app.wait_for("chat-22")?;
        assert_eq!(before[2], app.screen().id("chat-2")?);
        assert_eq!(app.screen().input_text("composer")?, Some("键入一条草稿"));
        Ok(())
    })
}

#[test]
fn folder_filter_and_draft_survive_chat_switch() -> Result<(), String> {
    demo(980., |app| {
        app.wait_for("@1")?;
        app.press("folder-1")?;
        app.wait_for_gone("chat-2", Duration::from_secs(2))?;
        app.wait_for("评审纪要草稿待发")?;
        app.press("chat-1")?;
        app.wait_for("composer")?;
        app.type_text("composer", "跨会话草稿")?;
        app.press("chat-3")?;
        app.wait_for("跨会话草稿")?;
        app.press("chat-1")?;
        app.settle();
        assert_eq!(app.screen().input_text("composer")?, Some("跨会话草稿"));
        app.press("folder-3")?;
        app.wait_for("chat-4")
    })
}

#[test]
fn emoji_edit_and_confirm_delete() -> Result<(), String> {
    demo(960., |app| {
        app.press("chat-1")?;
        app.wait_for("composer")?;
        app.type_text("composer", "Hello")?;
        app.press("emoji")?;
        app.press("🎉")?;
        app.settle();
        assert_eq!(app.screen().input_text("composer")?, Some("Hello🎉"));
        app.press("send")?;
        app.wait_for("bubble-101")?;
        app.type_text("composer", "unsent")?;
        app.right_click("bubble-101")?;
        app.wait_for("menu-Edit")?;
        app.press("menu-Edit")?;
        app.wait_for("mode=Edit(101)")?;
        app.clear("composer")?;
        app.type_text("composer", "Revised")?;
        app.press("send")?;
        app.wait_for("Revised")?;
        assert_eq!(app.screen().input_text("composer")?, Some("unsent"));
        app.right_click("bubble-101")?;
        app.wait_for("menu-Delete")?;
        app.press("menu-Delete")?;
        app.wait_for("确认删除")?;
        app.press("取消")?;
        app.wait_for("message-101")?;
        app.right_click("bubble-101")?;
        app.wait_for("menu-Delete")?;
        app.press("menu-Delete")?;
        app.press("确认删除")?;
        app.wait_for_gone("message-101", Duration::from_secs(3))
    })
}

#[test]
fn scrolling_reports_only_visible_media_not_recycled_rows() -> Result<(), String> {
    demo(390., |app| {
        app.press("chat-1")?;
        app.wait_for("thumbnail-4")?;
        // Leave less than one text row visible. The preceding sticker row
        // remains mounted as overscan but must no longer request pixels.
        let room_height = app
            .screen()
            .layout("timeline")?
            .unwrap()
            .bounds
            .size
            .height
            .0;
        let last_height = app
            .screen()
            .layout("message-5")?
            .unwrap()
            .bounds
            .size
            .height
            .0;
        app.set_viewport(Size::new(
            px(390.),
            px(1050. - room_height + last_height - 6.),
        ))?;
        app.settle();
        let viewport = app.screen().layout("timeline")?.unwrap().bounds;
        let sticker = app.screen().layout("message-4")?.unwrap().bounds;
        assert!(sticker.origin.y + sticker.size.height <= viewport.origin.y);
        assert!(snapshot(app)?.contains("visible=0"));
        let height = |id| {
            app.screen()
                .layout(id)
                .unwrap()
                .unwrap()
                .bounds
                .size
                .height
                .0
        };
        // Center the sticker even when a font or column width changes wrapping.
        let offset = height("message-5") + (height("message-4") - height("timeline")) * 0.5;
        app.scroll("timeline", px(-offset))?;
        app.wait_for("thumbnail-4")?;
        assert!(snapshot(app)?.contains("visible=1"));
        app.press("latest")?;
        app.wait_for_gone("thumbnail-4", Duration::from_secs(2))?;
        assert!(snapshot(app)?.contains("visible=0"));
        Ok(())
    })
}

#[test]
fn low_memory_evicts_idle_thumbnails_and_focus_restores_them() -> Result<(), String> {
    demo(980., |app| {
        app.press("chat-1")?;
        app.wait_for("thumbnail-4")?;
        app.set_environment("inactive", |e| e.lifecycle = Lifecycle::Inactive)?;
        assert!(snapshot(app)?.contains("focused=false"));
        app.send_host_event("low-memory", nsh_core::JsonValue::Null)?;
        app.wait_for_gone("thumbnail-4", Duration::from_secs(2))?;
        assert!(snapshot(app)?.contains("frames=0"));
        app.set_environment("active", |e| e.lifecycle = Lifecycle::Active)?;
        app.wait_for("thumbnail-4")
    })
}

#[test]
fn preview_save_as_and_send_photo() -> Result<(), String> {
    demo(1040., |app| {
        let dir = tempfile::tempdir().unwrap();
        let saved = dir.path().join("snapshot.png");
        app.press("chat-1")?;
        app.wait_for("preview-2")?;
        app.press("preview-2")?;
        app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
        app.on_pick_save_path(Some(saved.clone()))?;
        app.press("save-preview")?;
        app.wait_for("保存成功")?;
        assert_eq!(::image::image_dimensions(&saved).unwrap(), (1280, 640));
        app.press("close-preview")?;
        app.on_pick_paths(vec![saved])?;
        app.press("attach")?;
        app.press("照片")?;
        app.wait_for("发送附件")?;
        app.press("发送附件")?;
        app.wait_for_within("message-101", Duration::from_secs(10))
    })
}

#[component]
fn SetupRoot() -> impl IntoElement {
    let sandbox = data_dir().expect("test sandbox");
    session(bridge::CoreBridge::start(false, Some(sandbox)).unwrap())
}

#[test]
fn isolated_setup_validates_input_and_holds_session_lock() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    // A saved partial pair takes priority over environment and build-time
    // credentials. Never send parameters to TDLib or touch the real account.
    let config = dir.path().join("config.json");
    let initial = r#"{"api_id":123}"#;
    std::fs::write(&config, initial).unwrap();
    let mut cfg = EngineConfig::new(windowed_root::<SetupRoot>());
    cfg.data_dir = Some(dir.path().to_owned());
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for("auth")?;
    app.press("proxy-open")?;
    app.wait_for("proxies")?;
    app.press("dismiss")?;
    app.wait_for_gone("proxies", Duration::from_secs(2))?;
    assert_eq!(app.screen().input_text("setup-0")?, Some("123"));
    assert!(app.screen().layout("sidebar")?.is_none());
    assert!(
        teleaf_core::lock::SessionLock::acquire(dir.path())
            .unwrap_err()
            .contains("TG_DATA_DIR")
    );
    app.type_text("setup-1", "invalid")?;
    app.press("继续")?;
    app.wait_for("API Hash 应为官网提供的 32 位字符，请完整粘贴")?;
    assert_eq!(std::fs::read_to_string(config).unwrap(), initial);
    Ok(())
}

#[test]
fn avatar_files_fallback_and_eviction() -> Result<(), String> {
    demo(1024., |a| {
        a.wait_for("avatar-1001")?;
        a.wait_for("avatar-1002")?;
        a.wait_for("online-2")?;
        a.wait_for("initial-3")?;
        a.press("chat-1")?;
        a.wait_for("avatar-1101")?;
        a.wait_for("avatar-1102")?;
        assert!(snapshot(a)?.contains("avatars=4"));
        a.send_host_event("low-memory", nsh_core::JsonValue::Null)?;
        a.wait_for("initial-2")?;
        assert!(snapshot(a)?.contains("avatars=0"));
        a.set_environment("background", |e| e.lifecycle = Lifecycle::Background)?;
        a.set_environment("foreground", |e| e.lifecycle = Lifecycle::Active)?;
        a.wait_for("avatar-1101")?;
        a.set_environment("background", |e| e.lifecycle = Lifecycle::Background)?;
        assert!(snapshot(a)?.contains("avatars=0"));
        Ok(())
    })
}
#[test]
fn screenshot_staged_while_hidden_gets_a_preview_on_return() -> Result<(), String> {
    demo(940., |app| {
        app.press("chat-1")?;
        app.wait_for("composer")?;
        app.press("attach")?;
        app.press("queue")?;
        app.set_environment("hidden during paste", |e| {
            e.lifecycle = Lifecycle::Background
        })?;
        app.send_host_event("paste", serde_json::json!("image"))?;
        app.press("paste-attachment")?;
        app.wait_for("剪贴板图片")?;
        assert!(!app.shows("attachment-preview-0"));
        app.set_environment("back", |e| e.lifecycle = Lifecycle::Active)?;
        app.wait_for("attachment-preview-0")?;
        app.set_environment("hidden", |e| e.lifecycle = Lifecycle::Background)?;
        app.wait_for_gone("attachment-preview-0", Duration::from_secs(2))?;
        app.set_environment("back", |e| e.lifecycle = Lifecycle::Active)?;
        app.wait_for("attachment-preview-0")
    })
}

#[test]
fn attachment_previews_follow_selection_and_replaced_paths() -> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let one = temp.path().join("one.png");
    let two = temp.path().join("two.png");
    let make = |path: &std::path::Path, r: u8| {
        ::image::RgbaImage::from_pixel(4, 2, ::image::Rgba([r, 0, 0, 255]))
            .save(path)
            .unwrap()
    };
    make(&one, 42);
    make(&two, 128);
    demo(960., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        let add = |a: &mut Headless, paths| -> Result<(), String> {
            a.on_pick_paths(paths)?;
            a.press("add-file")?;
            a.wait_for("attachment-preview-0")
        };
        a.press("attach")?;
        a.press("queue")?;
        add(a, vec![one.clone(), two.clone()])?;
        a.wait_for("attachment-preview-1")?;
        a.press("remove-0")?;
        a.wait_for("1 / 10 项")?;
        a.wait_for("attachment-preview-0")?;
        assert!(snapshot(a)?.contains("local=Some(128)"));
        a.press("remove-0")?;
        a.wait_for("0 / 10 项")?;
        make(&two, 221);
        add(a, vec![two.clone()])?;
        assert!(snapshot(a)?.contains("local=Some(221)"));
        a.press("dismiss")?;
        assert!(snapshot(a)?.contains("previews=0"));
        Ok(())
    })
}

#[cfg(windows)]
#[test]
#[ignore = "requires a generated CF_DIB fixture on a disposable Windows CI runner"]
fn windows_system_clipboard_to_photo() -> Result<(), String> {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    demo(980., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        a.press("attach")?;
        a.press("queue")?;
        a.press("paste-attachment")?;
        a.wait_for("attachment-preview-0")?;
        a.wait_for("剪贴板图片")?;
        a.press("照片压缩")?;
        a.type_text("caption", "CF_DIB")?;
        a.press("send-queue")?;
        a.wait_for_within("message-101", Duration::from_secs(10))?;
        assert!(
            a.screen()
                .texts()
                .iter()
                .any(|line| line.ends_with(".jpg CF_DIB"))
        );
        Ok(())
    })
}

#[test]
fn windows_bitmap_screenshot_pastes_previews_and_sends() -> Result<(), String> {
    // NSH wraps a clipboard CF_DIB in a BMP header. BI_RGB uses padding,
    // not transparent alpha, and negative height means top-down rows.
    let mut bmp = vec![0u8; 62];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&62_u32.to_le_bytes());
    bmp[10..14].copy_from_slice(&54_u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40_u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&1_i32.to_le_bytes());
    bmp[22..26].copy_from_slice(&(-2_i32).to_le_bytes());
    bmp[26..28].copy_from_slice(&1_u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&32_u16.to_le_bytes());
    bmp[54..].copy_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
    let file = host::stage(&bmp)?;
    assert_eq!(file.path.extension().unwrap(), "png");
    assert_eq!(
        ::image::open(&file.path).unwrap().to_rgba8().as_raw(),
        &[255, 0, 0, 255, 0, 0, 255, 255]
    );
    assert!(host::stage(&bmp[..55]).is_err());
    demo(980., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        let mut event = nsh_core::PasteEvent::default();
        event
            .files
            .push(nsh_core::PastedFile::new("shot.bmp", "image/bmp", bmp));
        a.paste("composer", &event)?;
        a.wait_for("attachment-preview-0")?;
        for id in ["attachment-preview-0", "remove-0", "caption", "send-queue"] {
            let layout = a.screen().layout(id)?.unwrap();
            assert!(!layout.hidden && !layout.clipped, "{id}: {layout:?}");
        }
        a.type_text("caption", "Windows screenshot")?;
        a.press("send-queue")?;
        a.wait_for_within("message-101", Duration::from_secs(10))?;
        assert!(a.screen().texts().iter().any(
            |line| line.starts_with("[演示附件] ") && line.ends_with(".jpg Windows screenshot")
        ));
        assert!(!a.shows("attachments"));
        Ok(())
    })
}

#[test]
fn native_paste_files_and_screenshot() -> Result<(), String> {
    demo(1024., |a| {
        a.press("chat-1")?;
        a.wait_for("composer")?;
        let mut event = nsh_core::PasteEvent::default();
        let mut data = std::io::Cursor::new(Vec::new());
        ::image::RgbaImage::new(3, 2)
            .write_to(&mut data, ::image::ImageFormat::Png)
            .unwrap();
        event.files.push(nsh_core::PastedFile::new(
            "shot.png",
            "image/png",
            data.into_inner(),
        ));
        a.paste("composer", &event)?;
        a.wait_for("1 / 10 项")?;
        a.paste("caption", &event)?;
        a.wait_for("2 / 10 项")?;
        a.wait_for("attachment-preview-1")?;
        a.press("dismiss")?;
        event.files.clear();
        // Match the native clipboard's file:///C:/... URI, not file://C:\...
        // (which would treat the drive as a remote authority).
        let dir = env!("CARGO_MANIFEST_DIR")
            .replace('\\', "/")
            .replace('%', "%25")
            .replace(' ', "%20");
        event
            .uris
            .push(format!("file:///{}/nsh.json", dir.trim_start_matches('/')));
        a.paste("composer", &event)?;
        a.wait_for("nsh.json")
    })
}

#[test]
fn keyboard_switch_completion_and_row_menu() -> Result<(), String> {
    demo(1024., |a| {
        a.right_click("chat-1")?;
        a.wait_for("置顶")?;
        a.press("置顶")?;
        a.wait_for_gone("置顶", Duration::from_secs(2))?;
        a.press("quick")?;
        a.wait_for("quick-query")?;
        a.type_text("quick-query", "讨论")?;
        a.wait_for("quick-3")?;
        a.press_key("down")?;
        a.press_key("enter")?;
        a.wait_for("话题")?;
        // Non-bot chats must never show fake hardcoded "/" commands; test real "@" mention completion.
        a.type_text("composer", "@")?;
        a.wait_for("complete-1")?;
        a.press_key("down")?;
        a.press_key("tab")?;
        a.settle();
        let completed = a.screen().input_text("composer")?.unwrap();
        assert!(
            completed.contains("tg://user?id=") || completed.starts_with('@'),
            "expected real mention completion, got {completed:?}"
        );
        Ok(())
    })
}

#[component]
fn TrafficLightProbe() -> impl IntoElement {
    let open = signal(true);
    view()
        .size_full()
        .flex_row()
        .child(
            view()
                .absolute()
                .w_full()
                .child(views::window_bar(56., view().test_id("viewer-inner"))),
        )
        .child(when(
            move || open.get(),
            || {
                view().w(px(320.)).child(views::header_bar(
                    view()
                        .test_id("sidebar-inner")
                        .child(view().test_id("quick").flex_1().h(px(32.))),
                ))
            },
        ))
        .child(
            view().flex_1().child(views::header_bar(
                view().test_id("room-inner").child(
                    view()
                        .test_id("sidebar-toggle")
                        .w(px(32.))
                        .h(px(32.))
                        .on_press(move || open.update(|v| *v = !*v)),
                ),
            )),
        )
}

#[test]
fn desktop_headers_clear_macos_traffic_lights_and_gtk_caption_buttons() {
    use nsh_core::{
        ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem,
        element::{Environment, Root},
        geometry::Edges,
        platform::Os,
    };
    let mut core = Core::new(ApproxTextEngine, Size::new(px(1060.), px(760.)));
    core.set_environment(Environment {
        os: Os::MacOs,
        window: Size::new(px(1060.), px(760.)),
        title_bar: Edges {
            top: px(52.),
            left: px(78.),
            right: px(0.),
            bottom: px(0.),
        },
        ..Default::default()
    });
    core.mount_root(&Root::of::<TrafficLightProbe>());
    let batch = core.commit().expect("initial frame");
    let find_id = |b: &MountBatch, name: &str| {
        b.items
            .iter()
            .find_map(|item| match item {
                MountItem::ViewProps { id, props } if props.test_id.as_deref() == Some(name) => {
                    Some(*id)
                }
                _ => None,
            })
            .unwrap()
    };
    let last_x = |b: &MountBatch, target| {
        b.items
            .iter()
            .filter_map(|item| match item {
                MountItem::Frame { id, frame } if *id == target => Some(frame.origin.x.0),
                _ => None,
            })
            .next_back()
            .unwrap()
    };
    let viewer_inner_id = find_id(&batch, "viewer-inner");
    assert_eq!(
        last_x(&batch, viewer_inner_id),
        78.,
        "media viewer must clear the macOS window buttons"
    );
    let sidebar_inner_id = find_id(&batch, "sidebar-inner");
    let room_inner_id = find_id(&batch, "room-inner");
    let toggle_id = find_id(&batch, "sidebar-toggle");
    assert_eq!(
        last_x(&batch, sidebar_inner_id),
        78.,
        "left sidebar header_bar failed to reserve 78pt for macOS traffic lights"
    );
    assert_eq!(
        last_x(&batch, room_inner_id),
        0.,
        "room header_bar should not indent while sidebar is open"
    );
    assert!(core.component_event(toggle_id, EventKind::Press, &EventPayload::None));
    let collapsed = core.commit().expect("collapsed frame");
    assert_eq!(
        last_x(&collapsed, room_inner_id),
        78.,
        "collapsed room header_bar failed to step aside 78pt for macOS traffic lights"
    );

    // Headless desktop windows have no decorations. Inject GTK caption
    // insets directly into the core to exercise split left/right layouts.
    let size = Size::new(px(320.), px(360.));
    let mut linux = Core::new(ApproxTextEngine, size);
    linux.set_environment(Environment {
        os: Os::Linux,
        window: size,
        title_bar: Edges {
            top: px(44.),
            left: px(44.),
            right: px(96.),
            bottom: px(0.),
        },
        ..Default::default()
    });
    linux.mount_root(&Root::of::<TrafficLightProbe>());
    let batch = linux.commit().unwrap();
    let inner = find_id(&batch, "viewer-inner");
    let bounds = batch
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            MountItem::Frame { id, frame } if *id == inner => Some(frame),
            _ => None,
        })
        .unwrap();
    assert_eq!(bounds.origin.x, px(44.));
    assert_eq!(bounds.right(), px(224.));
}

#[component]
fn FloatingDemo() -> impl IntoElement {
    let pinned = signal(true);
    provide_context(DesktopWindow { pin: Some(pinned) });
    view().flex_1().child(demo_body()).child(text(
        move || if pinned.get() { "floating" } else { "normal" },
    ))
}

#[test]
fn linux_tiles_keep_controls_and_drafts_visible() -> Result<(), String> {
    #[component]
    fn LinuxDemo() -> impl IntoElement {
        provide_context(DesktopWindow::new(true));
        session(bridge::CoreBridge::start(true, None).unwrap())
    }
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<LinuxDemo>());
    cfg.environment.os = nsh_core::platform::Os::Linux;
    cfg.viewport = Size::new(px(320.), px(360.));
    cfg.content_culling = true;
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for_within("chat-1", Duration::from_secs(12))?;
    assert!(app.screen().layout("window-pin")?.is_none());
    app.press("chat-1")?;
    app.wait_for("composer")?;
    app.type_text("composer", "平铺草稿")?;
    let editor = app.screen().id("composer")?;
    for (w, h) in [
        (320., 360.),
        (640., 360.),
        (960., 540.),
        (639., 720.),
        (932., 360.),
        (320., 360.),
    ] {
        app.set_viewport(Size::new(px(w), px(h)))?;
        let screen = app.screen();
        let settings = screen.layout("settings-open")?.unwrap().bounds;
        assert!(settings.right() <= px(w), "{settings:?}");
        assert_eq!(screen.layout("sidebar")?.is_some(), w >= 640.);
        assert_eq!(screen.id("composer")?, editor);
        assert_eq!(screen.input_text("composer")?, Some("平铺草稿"));
        let send = screen.layout("send")?.unwrap().bounds;
        assert!(send.bottom() <= px(h) && send.right() <= px(w), "{send:?}");
        assert!(screen.layout("timeline")?.unwrap().bounds.size.height >= px(160.));
    }
    app.press("emoji")?;
    app.wait_for("picker")?;
    let picker = app.screen().layout("picker")?.unwrap().bounds;
    assert!(picker.right() <= px(320.) && picker.origin.x >= px(0.));
    assert!(picker.bottom() <= app.screen().layout("composer")?.unwrap().bounds.origin.y);
    app.press("close-picker")?;
    app.press("find")?;
    app.wait_for("keyword")?;
    app.press("filter-Photo")?;
    app.settle();
    let keyword = app.screen().layout("keyword")?.unwrap().bounds;
    assert!(keyword.size.width >= px(72.), "{keyword:?}");
    assert!(app.screen().layout("timeline")?.unwrap().bounds.size.height >= px(48.));
    app.press("dismiss")?;
    app.press_key("mod+k")?;
    app.wait_for("quick-query")?;
    app.type_text("quick-query", "小林")?;
    app.set_viewport(Size::new(px(960.), px(360.)))?;
    app.wait_for("quick-query")?;
    assert_eq!(app.screen().input_text("quick-query")?, Some("小林"));
    app.press_key("escape")?;
    app.press("settings-open")?;
    app.wait_for("settings-detail")?;
    assert_eq!(
        app.screen().layout("settings")?.unwrap().bounds.size.height,
        px(360.)
    );
    app.set_viewport(Size::new(px(960.), px(850.)))?;
    app.wait_for("dock-switch")?;
    assert!(app.screen().layout("pin-switch")?.is_none());
    app.press("dock-switch")?;
    app.press("back-settings")?;
    app.wait_for_gone("sidebar", Duration::from_secs(2))?;
    assert_eq!(app.screen().input_text("composer")?, Some("平铺草稿"));
    Ok(())
}

#[test]
fn desktop_splits_by_default_and_keeps_the_dragged_ratio() -> Result<(), String> {
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<FloatingDemo>());
    cfg.viewport = Size::new(px(1000.), px(750.));
    cfg.environment.os = nsh_core::platform::Os::MacOs;
    cfg.content_culling = true;
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for_within("chat-1", Duration::from_secs(12))?;
    app.press("chat-1")?;
    app.wait_for("composer")?;
    app.type_text("composer", "未发送")?;
    let check = |app: &Headless, left, chat| -> Result<(), String> {
        let list = app.screen().layout("sidebar")?.unwrap().bounds;
        let room = app.screen().layout("room")?.unwrap().bounds;
        assert_eq!(list.size.width, px(left));
        assert_eq!(list.right(), room.origin.x);
        assert_eq!(room.size.width, px(chat));
        assert!(app.screen().layout("chat-drawer")?.is_none());
        Ok(())
    };
    check(&app, 357., 643.)?;
    app.drag(
        "sidebar-divider",
        Point::new(px(43.), px(0.)),
        Default::default(),
    )?;
    app.settle();
    check(&app, 400., 600.)?;
    app.set_viewport(Size::new(px(1200.), px(750.)))?;
    check(&app, 480., 720.)?;
    app.press("details-open")?;
    app.wait_for("details")?;
    check(&app, 480., 400.)?;
    app.set_viewport(Size::new(px(932.), px(750.)))?;
    check(&app, 260., 380.)?;
    app.set_viewport(Size::new(px(931.), px(750.)))?;
    app.wait_for("details")?;
    check(&app, 372., 559.)?;
    app.set_viewport(Size::new(px(932.), px(750.)))?;
    app.wait_for("details")?;
    check(&app, 260., 380.)?;
    app.press("back-details")?;
    app.set_viewport(Size::new(px(640.), px(750.)))?;
    check(&app, 260., 380.)?;
    let archived = app.screen().layout("folder-3")?.unwrap();
    assert!(archived.bounds.right() <= px(260.), "{archived:?}");
    app.set_viewport(Size::new(px(639.), px(750.)))?;
    app.wait_for_gone("sidebar", Duration::from_secs(2))?;
    assert!(app.screen().layout("sidebar-divider")?.is_none());
    app.press_key("mod+k")?;
    app.wait_for("quick-query")?;
    app.type_text("quick-query", "小林")?;
    app.set_viewport(Size::new(px(1000.), px(750.)))?;
    app.wait_for("quick-query")?;
    assert_eq!(app.screen().input_text("quick-query")?, Some("小林"));
    app.press_key("escape")?;
    app.wait_for_gone("quick-query", Duration::from_secs(2))?;
    check(&app, 400., 600.)?;
    assert_eq!(app.screen().input_text("composer")?, Some("未发送"));
    app.press("chat-2")?;
    app.wait_for("bubble-3")?;
    check(&app, 400., 600.)
}

#[test]
fn settings_resizes_and_controls_the_live_workspace() -> Result<(), String> {
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<FloatingDemo>());
    cfg.viewport = Size::new(px(490.), px(700.));
    cfg.environment.os = nsh_core::platform::Os::MacOs;
    cfg.environment.title_bar.left = px(78.);
    cfg.environment.title_bar.top = px(44.);
    cfg.content_culling = true;
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for_within("chat-1", Duration::from_secs(12))?;
    let bar = app.screen().layout("workspace-bar")?.unwrap().bounds;
    let quick = app.screen().layout("quick")?.unwrap().bounds;
    assert!(quick.origin.y >= bar.bottom());
    assert!(
        app.screen()
            .layout("settings-open")?
            .unwrap()
            .bounds
            .origin
            .x
            >= px(78.)
    );
    app.set_viewport(Size::new(px(960.), px(720.)))?;
    app.wait_for("welcome")?;
    assert_eq!(
        app.screen().layout("sidebar")?.unwrap().bounds.size.width,
        px(343.)
    );
    app.press("welcome-search")?;
    app.wait_for("quick-query")?;
    app.press_key("escape")?;
    app.press("chat-1")?;
    app.wait_for("composer")?;
    app.type_text("composer", "不要丢失的草稿")?;
    app.set_viewport(Size::new(px(380.), px(520.)))?;
    app.press("settings-open")?;
    app.wait_for("settings-search")?;
    assert!(app.screen().layout("settings-detail")?.is_none());
    app.type_text("settings-search", "隐藏消息正文")?;
    app.wait_for_gone("general", Duration::from_secs(2))?;
    app.press("notifications")?;
    app.wait_for("privacy-switch")?;
    app.press("privacy-switch")?;
    app.wait_for("收到一条新消息")?;
    app.press("notify-switch")?;
    app.wait_for("消息通知已关闭")?;
    app.press("settings-up")?;
    app.wait_for("clear-settings-search")?;
    app.press("clear-settings-search")?;
    app.wait_for("general")?;
    app.set_viewport(Size::new(px(960.), px(720.)))?;
    app.wait_for("pin-switch")?;
    let panel = app.screen().layout("settings")?.unwrap().bounds;
    assert!(panel.origin.x > px(0.) && panel.right() < px(960.));
    assert_eq!(
        app.screen()
            .layout("settings-index")?
            .unwrap()
            .bounds
            .size
            .width,
        px(238.)
    );
    app.press("pin-switch")?;
    app.press("dock-switch")?;
    app.press("wallpaper-switch")?;
    let sample = app.screen().layout("sample-message")?.unwrap().bounds;
    app.press("text-larger")?;
    app.press("text-larger")?;
    app.wait_for("120%")?;
    assert!(
        app.screen()
            .layout("sample-message")?
            .unwrap()
            .bounds
            .size
            .width
            > sample.size.width
    );
    app.press("theme-dark")?;
    assert_checked(&app, "theme-dark", Checked::True)?;
    app.press("storage")?;
    app.wait_for("清理缓存")?;
    app.set_viewport(Size::new(px(490.), px(700.)))?;
    app.wait_for("settings-up")?;
    app.wait_for("清理缓存")?;
    app.press_key("escape")?;
    app.wait_for("settings-index")?;
    app.press_key("escape")?;
    app.wait_for_gone("settings", Duration::from_secs(2))?;
    app.wait_for("normal")?;
    assert_eq!(app.screen().input_text("composer")?, Some("不要丢失的草稿"));
    app.press("window-search")?;
    app.wait_for("quick-query")?;
    app.press("drawer-settings")?;
    app.wait_for("settings-index")?;
    app.press("back-settings")?;
    app.wait_for_gone("chat-drawer", Duration::from_secs(2))?;
    app.set_viewport(Size::new(px(960.), px(720.)))?;
    assert!(app.screen().layout("sidebar")?.is_none());
    app.press("sidebar-toggle")?;
    app.wait_for("dock-chats")?;
    app.press("dock-chats")?;
    app.wait_for("sidebar")?;
    app.wait_for("room")?;
    app.press("settings-open")?;
    app.wait_for("theme-dark")?;
    assert_checked(&app, "theme-dark", Checked::True)?;
    app.wait_for("120%")?;
    app.press("text-reset")?;
    app.wait_for("100%")?;
    app.press("notifications")?;
    app.wait_for("消息通知已关闭")?;
    app.press("back-settings")?;
    app.wait_for_gone("settings", Duration::from_secs(2))
}

#[test]
fn floating_chat_drawer_keeps_the_room_and_can_be_docked() -> Result<(), String> {
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<FloatingDemo>());
    cfg.viewport = Size::new(px(490.), px(700.));
    cfg.environment.os = nsh_core::platform::Os::MacOs;
    cfg.environment.title_bar.left = px(78.);
    cfg.environment.title_bar.top = px(52.);
    cfg.content_culling = true;
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for_within("chat-1", Duration::from_secs(12))?;
    app.press("window-pin")?;
    app.wait_for("normal")?;
    app.press("chat-1")?;
    app.wait_for("composer")?;
    app.press("window-pin")?;
    app.wait_for("floating")?;
    app.type_text("composer", "保留草稿")?;
    let room = app.screen().layout("room")?.unwrap().bounds;
    let last = app.screen().layout("bubble-5")?.unwrap().bounds;
    app.press("emoji")?;
    app.press("id:picker >> 贴纸")?;
    app.wait_for("sticker-query")?;
    app.press("sidebar-toggle")?;
    app.wait_for("chat-drawer")?;
    app.wait_for_gone("picker", Duration::from_secs(2))?;
    app.wait_for("chat-2")?;
    assert_eq!(app.screen().layout("room")?.unwrap().bounds, room);
    assert_eq!(app.screen().layout("bubble-5")?.unwrap().bounds, last);
    let sheet = app.screen().layout("chat-drawer")?.unwrap().bounds;
    assert!(sheet.size.width.0 <= room.size.width.0 - 52.);
    app.press_key("escape")?;
    app.wait_for_gone("chat-drawer", Duration::from_secs(2))?;
    assert_eq!(app.screen().input_text("composer")?, Some("保留草稿"));
    app.set_viewport(Size::new(px(380.), px(520.)))?;
    for id in [
        "sidebar-toggle",
        "room-title",
        "find",
        "multi",
        "window-pin",
    ] {
        let control = app.screen().layout(id)?.unwrap();
        assert!(
            !control.clipped && control.bounds.size.width.0 > 0.,
            "{id} {control:?}"
        );
    }
    app.press_key("mod+b")?;
    app.wait_for("chat-2")?;
    app.press("chat-2")?;
    app.wait_for_gone("chat-drawer", Duration::from_secs(2))?;
    app.wait_for("bubble-3")?;
    app.right_click("bubble-3")?;
    app.wait_for("menu-Reply")?;
    let menu = app.screen().layout("message-menu")?.unwrap().bounds;
    assert!(menu.origin.x >= px(0.) && menu.right() <= px(380.));
    assert!(menu.origin.y >= px(52.) && menu.bottom() <= px(520.));
    app.press_key("escape")?;
    app.wait_for_gone("menu-Reply", Duration::from_secs(2))?;
    app.press_key("mod+k")?;
    app.wait_for("quick-query")?;
    app.wait_for("chat-drawer")?;
    app.press("close-chats")?;
    app.wait_for_gone("chat-drawer", Duration::from_secs(2))?;
    app.set_viewport(Size::new(px(960.), px(730.)))?;
    app.wait_for("sidebar")?;
    assert!(app.screen().layout("chat-drawer")?.is_none());
    app.press("chat-1")?;
    app.wait_for("sidebar")?;
    app.wait_for("composer")?;
    assert_eq!(app.screen().input_text("composer")?, Some("保留草稿"));
    app.press("sidebar-toggle")?;
    app.wait_for_gone("sidebar", Duration::from_secs(2))?;
    app.press("sidebar-toggle")?;
    app.wait_for("chat-drawer")?;
    app.press("close-chats")?;
    app.wait_for_gone("chat-drawer", Duration::from_secs(2))
}

#[test]
fn viewer_fits_floating_windows_and_only_offers_available_pages() -> Result<(), String> {
    let _guard = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(windowed_root::<FloatingDemo>());
    cfg.viewport = Size::new(px(490.), px(700.));
    cfg.environment.os = nsh_core::platform::Os::MacOs;
    cfg.environment.title_bar.left = px(78.);
    cfg.environment.title_bar.top = px(52.);
    let mut app = Headless::start(cfg).unwrap();
    app.wait_for_within("chat-1", Duration::from_secs(12))?;
    app.press("chat-1")?;
    app.wait_for("preview-2")?;
    app.press("preview-2")?;
    app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
    for (w, h) in [(490., 700.), (380., 520.)] {
        app.set_viewport(Size::new(px(w), px(h)))?;
        app.settle();
        let header = app.screen().layout("viewer-header")?.unwrap().bounds;
        assert!(
            header.bottom()
                <= app
                    .screen()
                    .layout("viewer-stage")?
                    .unwrap()
                    .bounds
                    .origin
                    .y
        );
        for id in [
            "viewer-author",
            "close-preview",
            "preview-next",
            "viewer-count",
            "viewer-caption",
            "viewer-tools",
            "save-preview",
        ] {
            let item = app.screen().layout(id)?.unwrap();
            assert!(
                !item.hidden
                    && !item.clipped
                    && item.bounds.size.width.0 > 0.
                    && item.bounds.size.height.0 > 0.,
                "{id} {item:?}"
            );
            assert!(
                item.bounds.right() <= px(w) && item.bounds.bottom() <= px(h),
                "{id} {item:?}"
            );
        }
    }
    app.wait_for("1 / 2")?;
    assert!(app.screen().layout("preview-prev")?.is_none());
    app.press("preview-next")?;
    app.wait_for("2 / 2")?;
    app.wait_for("preview-prev")?;
    assert!(app.screen().layout("preview-next")?.is_none());
    app.press("preview-prev")?;
    app.wait_for("1 / 2")?;
    app.press_key("escape")?;
    app.wait_for_gone("viewer", Duration::from_secs(2))
}
