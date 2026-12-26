use super::*;

fn phones(test: impl Fn(&mut Headless, f32, f32) -> Result<(), String>) -> Result<(), String> {
    for (width, height) in [(390., 844.), (412., 915.)] {
        demo_at(width, height, |app| {
            app.set_environment("phone", |e| {
                e.safe_area.top = px(47.);
                e.safe_area.bottom = px(34.);
                e.safe_area.left = px(4.);
                e.safe_area.right = px(4.);
            })?;
            test(app, width, height)
        })?;
    }
    Ok(())
}

fn fits(app: &mut Headless, id: &str, width: f32, bottom: f32) -> Result<(), String> {
    app.wait_for(id)?;
    let layout = app.screen().layout(id)?.unwrap();
    let b = layout.bounds;
    assert!(
        !layout.hidden
            && !layout.clipped
            && b.size.width.0 > 0.
            && b.size.height.0 > 0.
            && b.origin.x.0 >= 4.
            && b.origin.x.0 + b.size.width.0 <= width - 4.
            && b.origin.y.0 >= 47.
            && b.origin.y.0 + b.size.height.0 <= bottom,
        "{id}: {layout:?} outside {width} x {bottom}"
    );
    Ok(())
}

#[test]
fn gallery_swipes_page_only_at_fit_and_respect_safe_areas() -> Result<(), String> {
    phones(|app, w, h| {
        app.press("chat-1")?;
        app.wait_for("thumbnail-2")?;
        app.press("preview-2")?;
        app.wait_for("1 / 2")?;
        assert!(
            app.screen().layout("preview-placeholder")?.is_some()
                || app.screen().layout("preview-pixels")?.is_some()
        );
        app.wait_for_within("preview-pixels", Duration::from_secs(10))?;
        for id in [
            "viewer-author",
            "close-preview",
            "viewer-tools",
            "preview-next",
        ] {
            fits(app, id, w, h - 34.)?;
        }
        let swipe = |app: &mut Headless, x, y| {
            app.drag("viewer-stage", Point::new(px(x), px(y)), Default::default())
        };
        swipe(app, -22., 0.)?;
        swipe(app, -100., 125.)?;
        app.wait_for("1 / 2")?;
        app.press("zoom-in")?;
        app.wait_for("150%")?;
        swipe(app, -110., 5.)?;
        app.wait_for_within("panned", Duration::from_secs(10))?;
        app.wait_for("1 / 2")?;
        app.press("reset-zoom")?;
        app.wait_for("100%")?;
        swipe(app, -110., 5.)?;
        app.wait_for("2 / 2")?;
        swipe(app, -110., 0.)?;
        app.wait_for("2 / 2")?;
        swipe(app, 110., -5.)?;
        app.wait_for("1 / 2")?;
        app.press("close-preview")?;
        app.wait_for_gone("viewer", Duration::from_secs(2))
    })
}

#[test]
fn single_column_back_stack_and_headers() -> Result<(), String> {
    phones(|app, w, h| {
        assert!(app.screen().layout("room")?.is_none());
        app.press("chat-1")?;
        for id in ["back-list", "room-title", "find", "multi", "details-open"] {
            fits(app, id, w, h - 34.)?;
        }
        assert!(app.screen().layout("sidebar")?.is_none());
        app.press("details-open")?;
        app.wait_for("details")?;
        assert!(app.screen().layout("room")?.is_some());
        app.press("back-details")?;
        app.wait_for("room")?;
        app.press("back-list")?;
        app.wait_for("sidebar")?;
        assert!(app.screen().layout("room")?.is_none());
        app.press("settings-open")?;
        app.wait_for("settings")?;
        app.press("proxy-open")?;
        app.wait_for("proxies")?;
        app.press("dismiss")?;
        app.wait_for("settings")?;
        app.press("back-settings")?;
        app.press("chat-3")?;
        app.wait_for("话题")?;
        app.press("话题")?;
        app.wait_for("topic-11")?;
        app.press("dismiss")?;
        app.wait_for("room")?;
        app.back()?;
        app.wait_for("sidebar")
    })
}

#[test]
fn action_sheet_tap_and_long_press() -> Result<(), String> {
    phones(|app, w, h| {
        app.press("chat-1")?;
        fits(app, "bubble-5", w, h - 34.)?;
        app.press("bubble-5")?;
        app.wait_for("menu-Reply")?;
        for item in [
            "Reply",
            "React",
            "Copy",
            "Forward",
            "ToggleMultiSelect",
            "PinMessage",
            "SaveMessage",
            "Repeat",
            "Delete",
        ] {
            let layout = app
                .screen()
                .layout(&format!("menu-{item}"))?
                .unwrap_or_else(|| panic!("missing {item}"));
            assert!(layout.bounds.size.height.0 >= 44.);
        }
        app.press("menu-Reply")?;
        app.wait_for("mode=Reply(5)")?;
        app.press("取消")?;
        app.long_press("bubble-4")?;
        app.wait_for("menu-Preview")?;
        app.press("menu-React")?;
        app.wait_for("reactions")?;
        app.press("🔥")?;
        app.wait_for("id:reaction-4-0 >> 🔥 1")?;
        assert_pressed(app, "reaction-4-0", Checked::True)?;
        app.press("bubble-5")?;
        app.press("menu-ToggleMultiSelect")?;
        app.wait_for("已选 1")?;
        app.press("清除")?;
        app.wait_for("composer")
    })
}

#[test]
fn keyboard_and_safe_area_bound_composer_and_overlays() -> Result<(), String> {
    phones(|app, w, h| {
        app.press("chat-1")?;
        fits(app, "composer", w, h - 34.)?;
        app.type_text("composer", "unsent")?;
        app.set_environment("IME", |e| e.keyboard_height = px(310.))?;
        for id in ["composer", "send", "attach"] {
            fits(app, id, w, h - 310.)?;
        }
        for (button, panel, field) in [
            ("queue", "attachments", "caption"),
            ("贴纸", "stickers", "sticker-query"),
            ("find", "search", "keyword"),
        ] {
            if button == "queue" {
                app.press("attach")?;
            }
            if button == "贴纸" {
                app.press("emoji")?;
                app.press("id:picker >> 贴纸")?;
            } else {
                app.press(button)?;
            }
            fits(app, panel, w, h - 310.)?;
            app.wait_for(field)?;
            if button == "queue" {
                app.send_host_event("paste", serde_json::json!("image"))?;
                app.press("paste-attachment")?;
                app.wait_for("attachment-preview-0")?;
                for id in ["caption", "send-queue", "add-file", "dismiss"] {
                    fits(app, id, w, h - 310.)?;
                }
            }
            app.press(if button == "贴纸" {
                "close-picker"
            } else {
                "dismiss"
            })?;
            app.wait_for_gone(panel, Duration::from_secs(2))?;
        }
        app.set_environment("IME hidden", |e| e.keyboard_height = px(0.))?;
        assert_eq!(app.screen().input_text("composer")?, Some("unsent"));
        fits(app, "composer", w, h - 34.)
    })
}

#[test]
fn pressure_and_background_release_frames_without_idle_ticks() -> Result<(), String> {
    phones(|app, _, _| {
        app.press("chat-1")?;
        app.wait_for("thumbnail-4")?;
        app.wait(Duration::from_millis(500))?;
        // The exact budget cleared by NSH's UIKit and Android trim handlers.
        nsh_core::image::budget().clear();
        app.wait_for_gone("thumbnail-4", Duration::from_secs(2))?;
        assert!(snapshot(app)?.contains("frames=0"));
        app.set_environment("inactive", |e| e.lifecycle = Lifecycle::Inactive)?;
        app.set_environment("active", |e| e.lifecycle = Lifecycle::Active)?;
        app.wait_for("thumbnail-4")?;
        app.type_text("composer", "draft")?;
        assert!(snapshot(app)?.contains("deadline=true"));
        app.set_environment("background", |e| e.lifecycle = Lifecycle::Background)?;
        app.wait(Duration::from_millis(250))?;
        let state = snapshot(app)?;
        assert!(
            state.contains("deadline=false frames=0") && state.contains("focused=false draft=5"),
            "{state}"
        );
        app.wait(Duration::from_millis(1600))?;
        assert_eq!(state, snapshot(app)?);
        app.set_environment("inactive", |e| e.lifecycle = Lifecycle::Inactive)?;
        app.set_environment("active", |e| e.lifecycle = Lifecycle::Active)?;
        app.wait_for("thumbnail-4")?;
        assert!(snapshot(app)?.contains("focused=true draft=5"));
        Ok(())
    })
}
