use super::*;

#[test]
fn push_commands_send_only_valid_requests_and_redact_device_tokens() {
    use crate::{Command, PushDeviceToken, tdlib::TdCommand};
    let mut app = fixture();
    let (worker, requests) = TdWorker::test_pair();
    let now = Instant::now();
    for command in [
        Command::ProcessPushNotification(" ".into()),
        Command::RegisterPushDevice(PushDeviceToken::Fcm {
            token: String::new(),
        }),
    ] {
        assert!(app.dispatch(&worker, command, now).contains(D::NOTICE));
        assert!(app.notice_error && requests.try_recv().is_err());
    }
    let register = Command::RegisterPushDevice(PushDeviceToken::Fcm {
        token: "fixture-secret".into(),
    });
    assert!(!format!("{register:?}").contains("fixture-secret"));
    app.dispatch(&worker, register, now);
    app.dispatch(&worker, Command::ProcessPushNotification("{}".into()), now);
    for kind in ["registerDevice", "processPushNotification"] {
        let TdCommand::Request(value) = requests.try_recv().unwrap() else {
            panic!("expected a request")
        };
        assert_eq!(value["@type"], kind);
        assert!(value.get("@extra").is_none());
    }
    assert!(requests.try_recv().is_err());
}

#[test]
fn missing_image_repair_is_path_checked_bounded_and_respects_spoilers() {
    let mut app = fixture();
    app.demo = false;
    let (worker, commands) = TdWorker::test_pair();
    let photo = |hidden| {
        serde_json::json!({"@type":"messagePhoto","has_spoiler":hidden,"photo":{"sizes":[
        {"width":320,"photo":{"id":71,"local":{"is_downloading_completed":true,"path":"/thumb"}}},
        {"width":1800,"photo":{"id":72,"local":{"is_downloading_completed":true,"path":"/gone"}}}]}})
    };
    app.apply(TdEvent::Update(serde_json::json!({"@type":"updateNewMessage","message":{"chat_id":1,"id":42,"content":photo(false)}})));
    app.selected_message = Some(42);
    assert!(app.preview_selected().is_none());
    assert!(!app.missing_image(72, "/old"));
    assert!(app.missing_image(72, "/gone"));
    assert!(!app.missing_image(72, "/gone"));
    let media = app.selected_message().unwrap().media.as_ref().unwrap();
    assert_eq!(media.path.as_deref(), Some("/thumb"));
    assert!(media.detail_file().1.is_none());
    app.service_downloads(&worker);
    app.service_downloads(&worker);
    let crate::tdlib::TdCommand::Request(req) = commands.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(req["@type"], "downloadFile");
    assert_eq!(req["file_id"], 72);
    app.apply(TdEvent::Update(serde_json::json!({"@type":"file","@extra":req["@extra"],"id":72,"local":{"is_downloading_completed":true,"path":"/gone"}})));
    assert!(app.missing_image(72, "/gone"));
    app.service_downloads(&worker);
    assert!(commands.try_recv().is_err());
    assert!(app.failed_files.contains(&72));
    assert_eq!(app.preview_selected().unwrap()["file_id"], 72);
    app.apply(TdEvent::Update(serde_json::json!({"@type":"updateMessageContent","chat_id":1,"message_id":42,"new_content":photo(true)})));
    app.visible_media.push(71);
    assert!(app.missing_image(71, "/thumb"));
    app.service_downloads(&worker);
    assert!(commands.try_recv().is_err());
    assert!(app.preview_selected().is_none());
}

#[test]
fn sent_screenshot_keeps_the_actual_uploaded_file_until_deleted() {
    let mut app = fixture();
    app.demo = false;
    let image = clipboard::test_image();
    let path = image.path.clone();
    app.clipboard
        .submitted("attachment:1".into(), vec![std::sync::Arc::new(image)]);
    app.apply(TdEvent::Update(serde_json::json!({"@type":"message","@extra":"attachment:1","id":43,"chat_id":1,"sending_state":{"@type":"messageSendingStatePending"}})));
    let sent = serde_json::json!({"@type":"message","chat_id":1,"id":45,"is_outgoing":true,
        "content":{"@type":"messagePhoto","photo":{"sizes":[{"width":128,"photo":{"id":12}},{"width":1600,"photo":{"id":13,"local":{"is_downloading_completed":true,"path":path}}}]}}});
    app.apply(TdEvent::Update(serde_json::json!({"@type":"updateMessageSendSucceeded","old_message_id":43,"message":sent})));
    app.selected_message = Some(45);
    assert!(app.preview_selected().is_none());
    let (_, file) = app
        .selected_message()
        .unwrap()
        .media
        .as_ref()
        .unwrap()
        .detail_file();
    assert!(
        image::open(file.unwrap()).is_ok(),
        "preview still refers to a deleted upload"
    );
    app.apply(TdEvent::Update(
        serde_json::json!({"@type":"updateDeleteMessages","chat_id":1,"message_ids":[45]}),
    ));
    assert!(!path.exists());
}

#[test]
fn picked_photo_lives_only_as_long_as_the_attachment_queue() {
    use crate::Command;
    let mut app = fixture();
    let (worker, _) = TdWorker::test_pair();
    let now = Instant::now();
    let photo = clipboard::test_image();
    let path = photo.path.canonicalize().unwrap();
    app.dispatch(&worker, Command::OpenAttachments { photos: true }, now);
    app.dispatch(&worker, Command::AddAttachmentImage(photo), now);
    assert_eq!(
        app.attachments.as_ref().unwrap().selected,
        std::slice::from_ref(&path)
    );
    assert!(path.exists());
    app.dispatch(&worker, Command::CloseOverlays, now);
    assert!(!path.exists());
}

#[test]
fn export_file_uses_distinct_names_without_overwriting() {
    let directory = std::env::temp_dir().join(format!("teleaf-export-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("source");
    let downloads = directory.join("downloads");
    std::fs::write(&source, b"first").unwrap();
    let first = super::export_file(&source, Some("report.pdf"), &downloads).unwrap();
    std::fs::write(&source, b"second").unwrap();
    let second = super::export_file(&source, Some("report.pdf"), &downloads).unwrap();
    assert_eq!(first.file_name().unwrap(), "report.pdf");
    assert_eq!(second.file_name().unwrap(), "report (1).pdf");
    assert_eq!(std::fs::read(first).unwrap(), b"first");
    assert_eq!(std::fs::read(second).unwrap(), b"second");
    std::fs::remove_dir_all(&directory).unwrap();
}
#[test]
fn switching_chats_cancels_clipboard_even_when_returning_to_the_same_chat() {
    let mut app = fixture();
    let image = clipboard::test_image();
    let path = image.path.clone();
    app.clipboard =
        clipboard::State::queued(1, super::InputMode::Off, clipboard::Content::Image(image));
    app.selected_chat = Some(2);
    app.open_selected();
    app.selected_chat = Some(1);
    app.open_selected();
    assert!(app.clipboard.poll().is_none());
    assert!(app.attachments.is_none());
    assert!(!path.exists());
}
#[test]
fn deleting_selected_search_result_selects_a_remaining_message() {
    let mut app = fixture();
    app.show_search = true;
    app.store.search_results = app.store.messages.clone();
    app.selected_message = Some(2);
    app.apply(super::TdEvent::Update(serde_json::json!({
        "@type":"updateDeleteMessages", "chat_id":1, "message_ids":[2]
    })));
    assert_eq!(app.selected_message, Some(1));
    assert_eq!(app.active_messages().len(), 1);
}
#[test]
fn photo_preview_retries_missing_detail_download_when_quota_frees() {
    let mut app = fixture();
    app.store.messages[1].media = Some(store::MediaRef {
        file_id: 41,
        path: Some("/thumb.jpg".into()),
        kind: store::MediaKind::Photo,
        detail: Some(store::MediaFile {
            file_id: 42,
            path: None,
            size: 500_000,
            builtin_animation: false,
        }),
    });
    app.preview_message = Some(2);
    app.requested_files.extend([1, 2, 3, 4]);
    assert!(app.pending_preview_download().is_none());
    app.requested_files.remove(&1);
    let request = app.pending_preview_download().unwrap();
    assert_eq!(request["@type"], "downloadFile");
    assert_eq!(request["file_id"], 42);
    // Static WebP sticker previews also retry under download contention.
    app.requested_files.remove(&42);
    app.store.messages[1].media = Some(store::MediaRef {
        file_id: 99,
        path: None,
        kind: store::MediaKind::Sticker,
        detail: None,
    });
    let sticker_req = app.pending_preview_download().unwrap();
    assert_eq!(sticker_req["@type"], "downloadFile");
    assert_eq!(sticker_req["file_id"], 99);
}
#[test]
fn stale_clipboard_results_are_discarded_and_plain_text_uses_regular_paste() {
    let mut app = fixture();
    let image = clipboard::test_image();
    let path = image.path.clone();
    accept_clipboard(
        &mut app,
        2,
        InputMode::Off,
        Ok(clipboard::Content::Image(image)),
    );
    assert!(app.attachments.is_none());
    assert!(!path.exists());
    accept_clipboard(
        &mut app,
        1,
        InputMode::Off,
        Ok(clipboard::Content::Text("文字\n👩‍💻".into())),
    );
    assert_eq!(app.draft, "文字\n👩‍💻");
    assert!(app.input_mode == InputMode::Send);
    let image = clipboard::test_image();
    let path = image.path.clone();
    accept_clipboard(
        &mut app,
        1,
        InputMode::Off,
        Ok(clipboard::Content::Image(image)),
    );
    assert!(app.attachments.is_none());
    assert!(
        !path.exists(),
        "reply/input changes invalidate pending paste"
    );
}
#[test]
fn folder_modal_paste_does_not_change_hidden_composer() {
    let mut app = fixture();
    app.show_folders = true;
    app.draft = "保留草稿".into();
    app.draft_cursor = 3;
    super::paste_text(&mut app, "不应插入");
    assert_eq!(app.draft, "保留草稿");
    assert_eq!(app.draft_cursor, 3);
    assert!(app.input_mode == super::InputMode::Off);
    assert!(app.attachments.is_none());
}
#[test]
fn local_paths_never_go_to_the_outgoing_message_or_caption() {
    let (worker, requests) = TdWorker::test_pair();
    let image = clipboard::test_image();
    let path = image.path.to_str().unwrap();
    let value = format!("看看这张图 {path}");
    for pasted in [false, true] {
        let mut app = fixture();
        app.input_mode = InputMode::Reply(2);
        if pasted {
            paste_text(&mut app, &value);
        } else {
            app.draft = value.clone();
            assert!(submit_composer(&mut app, &worker));
        }
        let picker = app.attachments.as_mut().unwrap();
        assert!(picker.consume_path_draft && picker.photos);
        assert_eq!(picker.caption, "看看这张图");
        assert_eq!(picker.reply_to, Some(2));
        picker.focus = attachments::Focus::Caption;
        let second = clipboard::test_image();
        paste_text(&mut app, second.path.to_str().unwrap());
        let picker = app.attachments.as_ref().unwrap();
        assert_eq!(picker.selected.len(), 2);
        assert_eq!(picker.caption, "看看这张图");
        assert!(requests.try_recv().is_err());
    }
    let mut app = fixture();
    app.draft = "caption".into();
    paste_text(&mut app, "/Users/missing/teleaf-missing-drop-test.png");
    assert!(app.notice_error && app.attachments.is_none());
    assert_eq!(app.draft, "caption");
    paste_text(&mut app, path);
    assert_eq!(app.attachments.unwrap().caption, "caption");
}
