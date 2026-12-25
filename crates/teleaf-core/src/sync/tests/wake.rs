use super::{deliver, live_app, message, request};
use crate::{
    TdWorker,
    store::MessageScope,
    tdlib::{TdCommand, TdEvent},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn connection(ready: bool) -> TdEvent {
    let state = if ready {
        "connectionStateReady"
    } else {
        "connectionStateWaitingForNetwork"
    };
    TdEvent::Update(json!({"@type":"updateConnectionState","state":{"@type":state}}))
}
fn messages(items: Vec<Value>) -> Value {
    json!({"@type":"messages","messages":items})
}

#[test]
fn wake_repairs_gap_from_before_updates_without_overwriting_newer_content() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    let now = Instant::now();
    app.apply(connection(true));
    app.service(&worker, now, true);
    assert!(rx.try_recv().is_err());
    app.timeline_anchor = Some((1, 3));
    app.selected_message = Some(1);
    app.apply(connection(false));
    app.apply(TdEvent::Update(
        json!({"@type":"updateNewMessage","message":message(1,5)}),
    ));
    app.apply(connection(true));
    app.apply(connection(true));
    app.service(&worker, now, true);
    let fetch = request(&rx);
    assert_eq!(fetch["@type"], "getChatHistory");
    assert_eq!(fetch["from_message_id"], 2);
    assert!(fetch["offset"].as_i64().unwrap() < 0);
    app.apply(TdEvent::Update(json!({"@type":"updateMessageContent","chat_id":1,"message_id":5,"new_content":{"@type":"messageText","text":{"text":"new edit"}}})));
    deliver(
        &mut app,
        &fetch,
        messages(vec![
            message(1, 5),
            message(1, 4),
            message(2, 123),
            message(1, 3),
            message(1, 2),
        ]),
    );
    assert_eq!(
        app.store.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(app.store.messages.last().unwrap().text, "new edit");
    assert_eq!(app.timeline_anchor, Some((1, 3)));
    assert_eq!(app.selected_message, Some(1));
    assert_eq!(app.pending_messages, 3);
    assert!(!app.store.history_exhausted);
    app.apply(connection(true));
    app.service(&worker, now, true);
    assert!(rx.try_recv().is_err());
}

#[test]
fn wake_replaces_stalled_history_and_ignores_its_late_result() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    let now = Instant::now();
    app.selected_chat = Some(2);
    let old = app.open_selected().pop().unwrap();
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, now, true);
    let fresh = request(&rx);
    assert_eq!(fresh["@type"], "getChatHistory");
    assert_eq!(fresh["chat_id"], 2);
    assert_eq!(fresh["from_message_id"], 0);
    assert_ne!(fresh["@extra"], old["@extra"]);
    assert!(!deliver(&mut app, &old, messages(vec![message(2, 500)])).1);
    assert!(app.history_loading);
    deliver(&mut app, &fresh, messages(vec![message(2, 4)]));
    assert!(!app.history_loading);
    assert_eq!(app.store.messages.len(), 1);
    assert_eq!(app.store.messages[0].id, 4);
}

#[test]
fn wake_long_inactive_interval_waits_for_focus_and_does_not_poll() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    let now = Instant::now();
    app.apply(connection(true));
    app.service(&worker, now, true);
    app.set_window_focus(false, now);
    let resume = now + Duration::from_secs(3600);
    app.service(&worker, resume, false);
    assert!(rx.try_recv().is_err());
    app.set_window_focus(true, resume);
    app.service(&worker, resume, true);
    let fresh = request(&rx);
    assert_eq!(fresh["@type"], "getChatHistory");
    deliver(&mut app, &fresh, messages(vec![message(1, 3)]));
    for i in 1..=100 {
        let t = resume + Duration::from_secs(i);
        app.set_window_focus(false, t);
        app.set_window_focus(true, t);
        app.service(&worker, t, true);
    }
    assert!(rx.try_recv().is_err());
    assert!(app.next_sync_deadline(false).is_none());
}

#[test]
fn wake_failed_topic_retries_only_transient_errors_in_its_scope() {
    for code in [403, 429, 503] {
        let mut app = live_app();
        let (worker, rx) = TdWorker::test_pair();
        app.open_forum_topic(&worker, 1, 7, "seven".into());
        let old = request(&rx);
        app.apply(connection(false));
        app.apply(connection(true));
        deliver(&mut app, &old, json!({"@type":"error","code":code}));
        app.service(&worker, Instant::now(), true);
        if code != 503 {
            assert!(rx.try_recv().is_err());
            continue;
        }
        let fresh = request(&rx);
        assert_eq!(fresh["@type"], "getForumTopicHistory");
        assert_eq!(fresh["forum_topic_id"], 7);
        assert_ne!(fresh["@extra"], old["@extra"]);
        app.open_forum_topic(&worker, 1, 8, "eight".into());
        let _ = request(&rx);
        assert!(!deliver(&mut app, &fresh, messages(vec![message(1, 50)])).1);
        assert_eq!(app.store.message_scope, Some(MessageScope::Forum(8)));
        assert!(app.history_loading);
    }
}

#[test]
fn wake_drains_backlog_before_history_receipts_or_overdue_draft_writes() {
    let mut app = live_app();
    let (mut worker, rx) = TdWorker::test_pair();
    let (tx, events) = std::sync::mpsc::channel();
    worker.events = events;
    let start = Instant::now();
    app.input_mode = crate::InputMode::Send;
    app.draft = "local".into();
    app.observe_draft(start);
    app.record_viewport(vec![1, 2], true, start);
    tx.send(connection(false)).unwrap();
    tx.send(connection(true)).unwrap();
    for _ in 2..256 {
        tx.send(TdEvent::Update(
            json!({"@type":"ok","@extra":"lightweight-option"}),
        ))
        .unwrap();
    }
    tx.send(TdEvent::Update(json!({"@type":"updateChatDraftMessage","chat_id":1,"draft_message":{"input_message_text":{"text":{"text":"other device"}}}}))).unwrap();
    tx.send(TdEvent::Update(json!({"@type":"updateChatReadInbox","chat_id":1,"last_read_inbox_message_id":2,"unread_count":0}))).unwrap();
    let later = start + Duration::from_secs(3600);
    app.service(&worker, later, true);
    app.report_viewport(&worker, later);
    assert!(rx.try_recv().is_err(), "must finish drain first");
    app.service(&worker, later, true);
    app.report_viewport(&worker, later);
    assert_eq!(request(&rx)["@type"], "getChatHistory");
    assert!(rx.try_recv().is_err());
    assert_eq!(app.draft, "local");
    assert!(app.notice_error);
    assert!(app.flush_draft(later, true).is_none());
    app.draft.push('!');
    assert_eq!(
        app.flush_draft(later, true).unwrap()["@type"],
        "setChatDraftMessage"
    );
}

#[test]
fn wake_bounded_forward_pages_and_manual_continuation() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.store.chat_mut_by_id(1).unwrap().latest_message_id = 2000;
    app.apply(connection(false));
    // The live tail can arrive before the missing history pages.
    app.apply(TdEvent::Update(
        json!({"@type":"updateNewMessage","message":message(1,2000)}),
    ));
    app.apply(connection(true));
    for cursor in [2, 52, 102] {
        app.service(&worker, Instant::now(), true);
        let page = request(&rx);
        assert_eq!(page["from_message_id"], cursor);
        assert!(rx.try_recv().is_err());
        let range = (cursor + 1..=cursor + 50)
            .rev()
            .map(|id| message(1, id))
            .collect();
        deliver(&mut app, &page, messages(range));
    }
    app.service(&worker, Instant::now(), true);
    assert!(rx.try_recv().is_err());
    assert!(app.store.context_window);
    assert_eq!(app.store.messages.len(), 153);
    assert!(app.load_newer(&worker));
    let manual = request(&rx);
    assert_eq!(manual["from_message_id"], 152);
    deliver(&mut app, &manual, messages(vec![message(1, 153)]));
    assert!(app.load_newer(&worker));
    assert_eq!(request(&rx)["from_message_id"], 153);
}

#[test]
fn wake_discards_deleted_pages_and_cannot_cross_thread_or_chat() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.store.message_scope = Some(MessageScope::Discussion(7));
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    let first = request(&rx);
    assert_eq!(first["@type"], "getMessageThreadHistory");
    assert_eq!(first["message_id"], 7);
    let in_topic = |id, scope: MessageScope| {
        let mut m = message(1, id);
        m["topic_id"] = scope.json();
        m
    };
    app.apply(TdEvent::Update(
        json!({"@type":"updateDeleteMessages","chat_id":1,"message_ids":[3]}),
    ));
    deliver(
        &mut app,
        &first,
        messages(vec![in_topic(3, MessageScope::Discussion(7))]),
    );
    assert_eq!(app.store.messages.len(), 2);
    app.service(&worker, Instant::now(), true);
    let second = request(&rx);
    deliver(
        &mut app,
        &second,
        messages(vec![
            in_topic(5, MessageScope::Forum(7)),
            in_topic(4, MessageScope::Discussion(7)),
        ]),
    );
    assert_eq!(
        app.store.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
        [1, 2, 4]
    );
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    let third = request(&rx);
    app.selected_chat = Some(2);
    app.open_selected();
    assert!(!deliver(&mut app, &third, messages(vec![message(2, 5)])).1);
    assert!(app.store.messages.is_empty());
}

#[test]
fn wake_stale_unread_lookup_rechecks_marker_and_never_resets_a_newer_window() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.selected_chat = Some(2);
    let initial = app.open_selected().pop().unwrap();
    let marker = |n| {
        TdEvent::Update(
            json!({"@type":"updateChatReadInbox","chat_id":2,"last_read_inbox_message_id":n,"unread_count":80}),
        )
    };
    app.apply(marker(100));
    let old = deliver(&mut app, &initial, messages(vec![message(2, 300)]))
        .0
        .unwrap();
    app.apply(connection(false));
    app.apply(marker(200));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    let fresh = request(&rx);
    assert_eq!(fresh["from_message_id"], 200);
    assert!(!deliver(&mut app, &old, messages(vec![message(2, 101)])).1);
    deliver(&mut app, &fresh, messages(vec![message(2, 201)]));
    assert_eq!(app.timeline_anchor, Some((201, 0)));
    assert!(!app.history_loading);
}

#[test]
fn wake_denial_queued_after_disconnect_suppresses_background_replay() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    let first = request(&rx);
    app.apply(connection(false));
    deliver(&mut app, &first, json!({"@type":"error","code":429}));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    assert!(rx.try_recv().is_err());
}

#[test]
fn wake_stale_older_page_keeps_its_cursor_and_rejects_a_late_reply() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.store
        .replace_context(&[message(1, 50), message(1, 51)], 50);
    app.timeline_anchor = Some((51, 1));
    let old = app.load_older().unwrap();
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    let fresh = request(&rx);
    assert_eq!(fresh["from_message_id"], 50);
    assert_ne!(fresh["@extra"], old["@extra"]);
    deliver(&mut app, &fresh, messages(vec![message(1, 49)]));
    assert!(!deliver(&mut app, &old, messages(vec![message(1, 20)])).1);
    assert_eq!(app.store.oldest_message_id(), Some(49));
    assert_eq!(app.timeline_anchor, Some((51, 1)));
}

#[test]
fn wake_resume_rechecks_visibility_before_reporting_a_stale_viewport() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    let start = Instant::now();
    app.apply(connection(true));
    app.service(&worker, start, true);
    app.record_viewport(vec![1, 2], true, start);
    let later = start + Duration::from_secs(3600);
    app.service(&worker, later, true);
    assert_eq!(request(&rx)["@type"], "getChatHistory");
    app.report_viewport(&worker, later);
    assert!(rx.try_recv().is_err());
    app.record_viewport(vec![2], true, later);
    app.report_viewport(&worker, later + Duration::from_millis(300));
    assert_eq!(request(&rx)["message_ids"], json!([2]));
}

#[test]
fn wake_pending_page_waits_for_search_and_is_invalidated_on_logout() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    let first = request(&rx);
    app.show_search = true;
    deliver(&mut app, &first, messages(vec![message(1, 3)]));
    app.service(&worker, Instant::now(), true);
    assert!(rx.try_recv().is_err());
    assert_eq!(app.store.messages.len(), 2);
    app.clear_message_search();
    app.service(&worker, Instant::now(), true);
    let second = request(&rx);
    assert_eq!(second["from_message_id"], 2);
    app.apply(TdEvent::Update(json!({"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateLoggingOut"}})));
    assert!(!deliver(&mut app, &second, messages(vec![message(1, 3)])).1);
    assert_eq!(app.store.messages.len(), 2);
}

#[test]
fn wake_hidden_queue_failure_waits_for_next_edge_and_never_overrides_proxy() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    let now = Instant::now();
    app.apply(connection(false));
    app.set_window_focus(false, now);
    app.apply(connection(true));
    app.service(&worker, now, true);
    assert!(rx.try_recv().is_err());
    for _ in 0..128 {
        worker.request(Value::Null).unwrap();
    }
    app.set_window_focus(true, now);
    app.service(&worker, now, true);
    assert!(app.notice_error && !app.history_loading);
    assert_eq!(rx.try_iter().count(), 128);
    app.apply(connection(true));
    app.service(&worker, now, true);
    assert!(rx.try_recv().is_err());
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, now, true);
    assert_eq!(request(&rx)["@type"], "getChatHistory");
    assert!(rx.try_recv().is_err());
}

#[test]
fn wake_context_and_search_never_jump_to_latest_or_send() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.store.replace_context(&[message(1, 99)], 99);
    app.timeline_anchor = Some((99, 2));
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    assert!(rx.try_recv().is_err());
    assert!(app.store.context_window);
    assert_eq!(app.timeline_anchor, Some((99, 2)));
    app.store.context_window = false;
    app.show_search = true;
    app.apply(connection(false));
    app.apply(connection(true));
    app.service(&worker, Instant::now(), true);
    assert!(
        !rx.try_iter()
            .any(|cmd| matches!(cmd, TdCommand::Request(_)))
    );
}
