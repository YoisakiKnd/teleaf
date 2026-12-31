use crate::{
    App, InputMode, QuickSwitcher, TdWorker, interaction,
    store::ChatPeer,
    tdlib::{TdCommand, TdEvent},
    ui,
};
use serde_json::{Value, json};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};
type Response = (Option<Value>, bool);
fn request(commands: &Receiver<TdCommand>) -> Value {
    let TdCommand::Request(value) = commands.try_recv().expect("TDLib request") else {
        panic!("unexpected TDLib command");
    };
    value
}

fn deliver(app: &mut App, sent: &Value, mut response: Value) -> Response {
    response["@extra"] = sent["@extra"].clone();
    app.apply(TdEvent::Update(response))
}

fn message(chat: i64, id: i64) -> Value {
    json!({"@type":"message", "chat_id":chat, "id":id, "content":{
        "@type":"messageText", "text":{"text":format!("消息 {id}")}
    }})
}

fn live_app() -> App {
    let mut app = ui::tests::fixture();
    app.demo = false;
    app.composer_focus = false;
    app.reset_draft_snapshot();
    app
}
#[test]
fn stage5b_tags_filters_and_search_pages() {
    use crate::parity::MediaFilter;
    let mut filter = MediaFilter::All;
    for suffix in [
        "Empty",
        "Photo",
        "Video",
        "Document",
        "Audio",
        "VoiceNote",
        "Animation",
        "Url",
        "UnreadMention",
        "Pinned",
    ] {
        assert_eq!(filter.tdlib_type(), format!("searchMessagesFilter{suffix}"));
        filter = filter.next();
    }
    assert_eq!(filter, MediaFilter::All);
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.store.apply(&json!({"@type":"updateMessageContent","chat_id":1,"message_id":2,"new_content":{"@type":"messageText","text":{"text":"#test $ABC","entities":[{"offset":0,"length":5,"type":{"@type":"textEntityTypeHashtag"}},{"offset":6,"length":4,"type":{"@type":"textEntityTypeCashtag"}}]}}}));
    let items = app.selected_message().unwrap().links_and_mentions();
    assert_eq!(items.len(), 2);
    app.link_picker = Some(crate::LinkPicker { items, selected: 1 });
    interaction::perform_target(&mut app, &worker, ui::Target::LinkEntry(1));
    let first = request(&rx);
    assert_eq!(first["query"], "$ABC");
    deliver(
        &mut app,
        &first,
        json!({"@type":"foundChatMessages","messages":[message(1,50)],"next_from_message_id":49}),
    );
    assert!(app.search_has_more());
    crate::handle_ready_key(&mut app, &worker, crate::KeyCode::Char('g'));
    app.more_search(&worker);
    let second = request(&rx);
    assert_eq!(second["from_message_id"], 49);
    assert!(rx.try_recv().is_err());
    deliver(
        &mut app,
        &second,
        json!({"@type":"foundChatMessages","messages":[message(1,20)],"next_from_message_id":0}),
    );
    assert_eq!(app.store.search_results[0].id, 20);
    assert!(!app.search_has_more());
}

#[test]
fn stage5b_global_bottom_replaces_results_and_drops_stale_titles() {
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    let now = Instant::now();
    app.quick_switcher = Some(QuickSwitcher {
        query: "needle".into(),
        global_messages: true,
        ..Default::default()
    });
    app.service_global_search(&worker, now);
    app.service_global_search(&worker, now + Duration::from_secs(1));
    let first = request(&rx);
    deliver(
        &mut app,
        &first,
        json!({"@type":"foundMessages","messages":[message(1,10)],"next_offset":"opaque:2"}),
    );
    crate::handle_ready_key(&mut app, &worker, crate::KeyCode::Down);
    let next = request(&rx);
    assert_eq!(next["offset"], "opaque:2");
    assert!(!app.more_global(&worker));
    deliver(
        &mut app,
        &next,
        json!({"@type":"foundMessages","messages":[message(2,8)],"next_offset":""}),
    );
    deliver(
        &mut app,
        &first,
        json!({"@type":"foundMessages","messages":[]}),
    );
    assert_eq!(app.global_hit_key(0), Some((2, 8)));
    assert!(!app.global_has_more());
}

#[test]
fn stage5b_reply_keyboard_bounds_one_time_and_force_reply() {
    use crate::KeyCode::*;
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    let push = |app: &mut App, id, markup: Value| {
        let mut m = message(1, id);
        m["reply_markup"] = markup;
        app.apply(TdEvent::Update(
            json!({"@type":"updateNewMessage","message":m}),
        ));
    };
    let mut row = vec![json!({"text":"中".repeat(60)}); 7];
    row[1] = json!({"text":"**literal**"});
    push(
        &mut app,
        3,
        json!({"@type":"replyMarkupShowKeyboard","one_time":true,"resize_keyboard":true,"input_field_placeholder":"Choose","rows":vec![row;9]}),
    );
    let k = app.keyboard().unwrap();
    assert_eq!(k.rows.len(), 8);
    assert_eq!(k.rows[0].len(), 6);
    assert_eq!(k.rows[0][0].text.chars().count(), 48);
    assert!(k.resize && k.placeholder == "Choose");
    for key in [F(8), Right, Enter] {
        crate::handle_ready_key(&mut app, &worker, key);
    }
    let sent = request(&rx);
    assert_eq!(sent["input_message_content"]["text"]["text"], "**literal**");
    assert!(app.keyboard().unwrap().hidden);
    push(&mut app, 4, json!({"@type":"replyMarkupRemoveKeyboard"}));
    assert!(app.keyboard().is_none());
    push(&mut app, 5, json!({"@type":"replyMarkupForceReply"}));
    assert!(app.composer_focus && app.input_mode == InputMode::Reply(5));
    app.draft = "existing".into();
    push(&mut app, 6, json!({"@type":"replyMarkupForceReply"}));
    assert!(app.input_mode == InputMode::Reply(5));
}

#[test]
fn stage5b_bot_commands_mentions_and_emoji_complete_at_cursor() {
    use crate::KeyCode::*;
    let mut app = live_app();
    let (worker, rx) = TdWorker::test_pair();
    app.store.chat_mut_by_id(1).unwrap().peer = Some(ChatPeer::Private(33));
    app.store.apply_user(
        &json!({"first_name":"Demo","username":"demobot","type":{"@type":"userTypeBot"}}),
        33,
        false,
    );
    app.refresh_visible_chat_info(&worker);
    let full = rx
        .try_iter()
        .find_map(|v| match v {
            TdCommand::Request(r) if r["@type"] == "getUserFullInfo" => Some(r),
            _ => None,
        })
        .unwrap();
    deliver(
        &mut app,
        &full,
        json!({"@type":"userFullInfo","bot_info":{"commands":vec![json!({"command":"list","description":"Show all"});70]}}),
    );
    assert_eq!(app.store.chat(1).unwrap().bot_commands.len(), 64);
    app.input_mode = InputMode::Send;
    app.composer_focus = true;
    for (prefix, expected) in [
        ("/li", "/list "),
        ("hi @de", "hi @demobot "),
        (":thu", "👍"),
        (":hea", "❤️"),
        (":fire", "🔥"),
    ] {
        app.draft = prefix.into();
        app.draft_cursor = usize::MAX;
        assert!(!app.suggestions().is_empty());
        crate::handle_ready_key(&mut app, &worker, Tab);
        assert_eq!(app.draft, expected);
    }
    app.draft = ":th".into();
    app.draft_cursor = usize::MAX;
    for key in [Down, Up, Esc] {
        crate::handle_ready_key(&mut app, &worker, key);
    }
    assert!(app.composer_focus && app.suggestions().is_empty());
    crate::handle_ready_key(&mut app, &worker, Char('u'));
    crate::handle_ready_key(&mut app, &worker, Down);
    crate::handle_ready_key(&mut app, &worker, Enter);
    assert_eq!(app.draft, "👎");
}

#[test]
fn quick_search_hydrates_and_opens_a_chat_outside_the_folder() {
    let mut app = live_app();
    let (worker, commands) = TdWorker::test_pair();
    app.quick_switcher = Some(QuickSwitcher {
        query: "public_name".into(),
        ..Default::default()
    });
    app.service_quick_search(&worker);
    let local = request(&commands);
    assert_eq!(local["@type"], "searchChats");
    let (server, _) = deliver(&mut app, &local, json!({"@type":"chats","chat_ids":[]}));
    let server = server.unwrap();
    assert_eq!(server["@type"], "searchChatsOnServer");
    let (public, changed) = deliver(
        &mut app,
        &server,
        json!({"@type":"chats","chat_ids":[90,90]}),
    );
    assert!(!changed);
    assert_eq!(public.unwrap()["@type"], "searchPublicChats");
    app.service_quick_search(&worker);
    let fetch = request(&commands);
    assert_eq!(fetch["chat_id"], 90);
    deliver(
        &mut app,
        &fetch,
        json!({"@type":"chat","id":90,"title":"频道标题"}),
    );
    // Username/server ranking is authoritative even when the title does not match.
    assert_eq!(app.store.quick_switch_entries("public_name")[0].0, 90);
    assert!(app.store.chat(90).is_none());
    interaction::perform_target(&mut app, &worker, ui::Target::QuickSwitchChat(90));
    assert_eq!(app.store.active_chat, Some(90));
    assert_eq!(request(&commands)["@type"], "closeChat");
    assert_eq!(request(&commands)["@type"], "openChat");
    let get_chat = request(&commands);
    deliver(
        &mut app,
        &get_chat,
        json!({"@type":"chat","id":90,"title":"频道标题"}),
    );
    assert_eq!(app.store.chat_title(90), "频道标题");
    assert_eq!(
        request(&commands)["filter"]["@type"],
        "searchMessagesFilterPinned"
    );
    assert_eq!(request(&commands)["@type"], "getChatHistory");
}

#[test]
fn jumps_reject_old_generations_and_history_after_reopening_the_same_chat() {
    let mut app = live_app();
    let (worker, commands) = TdWorker::test_pair();
    let old_history = app.history_request(1, 0);
    interaction::perform_target(&mut app, &worker, ui::Target::ReferencedMessage(30));
    let first = request(&commands);
    assert!(app.quote_back.is_some());
    app.jump_to(&worker, 40);
    let last = request(&commands);
    assert_eq!(
        deliver(
            &mut app,
            &first,
            json!({"@type":"messages","messages":[message(1,30)]})
        ),
        (None, false)
    );
    assert!(
        deliver(
            &mut app,
            &last,
            json!({"@type":"messages","messages":[message(1,41),message(1,40),message(1,39)]})
        )
        .1
    );
    assert_eq!(app.selected_message, Some(40));
    assert!(app.reveal_message);
    assert_eq!(
        app.store.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
        [39, 40, 41]
    );
    app.selected_chat = Some(2);
    app.open_selected();
    app.selected_chat = Some(1);
    app.open_selected();
    assert_eq!(
        deliver(
            &mut app,
            &old_history,
            json!({"@type":"messages","messages":[message(1,99)]})
        ),
        (None, false)
    );
    assert!(app.store.messages.is_empty());
    assert!(app.history_loading);
}

#[test]
fn rendered_viewport_excludes_offscreen_messages_and_modal_frames() {
    use ratatui::{Terminal, backend::TestBackend};

    let mut app = live_app();
    for id in 3..=50 {
        app.store
            .apply(&json!({"@type":"updateNewMessage","message":message(1,id)}));
    }
    let mut terminal = Terminal::new(TestBackend::new(100, 28)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
    assert!(app.visible_read_ids.contains(&50));
    assert!(!app.visible_read_ids.contains(&1));
    assert!(app.visible_read_ids.len() < app.store.messages.len());
    app.show_help = true;
    terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
    assert!(app.visible_read_ids.is_empty());
}

#[test]
fn media_reaction_and_quote_clicks_only_select_during_multiselect() {
    let mut app = live_app();
    let (worker, commands) = TdWorker::test_pair();
    for target in [
        ui::Target::Media(2),
        ui::Target::Reaction(2, 0),
        ui::Target::Quote(2, 90),
    ] {
        app.multi_select = vec![1];
        interaction::perform_target(&mut app, &worker, target);
        assert_eq!(app.multi_select, [1, 2]);
        assert!(app.preview_message.is_none() && app.quote_back.is_none());
        assert!(commands.try_recv().is_err());
    }
}

#[test]
fn shared_media_ignores_old_queries_and_wrong_chat_results() {
    let mut app = live_app();
    let (worker, commands) = TdWorker::test_pair();
    app.input_mode = InputMode::Search;
    app.parity.filter = crate::parity::MediaFilter::Photo;
    assert!(crate::submit_composer(&mut app, &worker));
    let first = request(&commands);
    assert_eq!(first["filter"]["@type"], "searchMessagesFilterPhoto");
    assert_eq!(first["query"], "");
    app.input_mode = InputMode::Search;
    app.parity.filter = crate::parity::MediaFilter::Voice;
    assert!(crate::submit_composer(&mut app, &worker));
    let second = request(&commands);
    assert_eq!(second["filter"]["@type"], "searchMessagesFilterVoiceNote");
    assert!(
        !deliver(
            &mut app,
            &first,
            json!({"@type":"foundChatMessages","messages":[message(1,9)]})
        )
        .1
    );
    assert!(app.store.search_results.is_empty());
    let found: Vec<_> = std::iter::once(message(2, 900))
        .chain((100..165).map(|id| message(1, id)))
        .collect();
    deliver(
        &mut app,
        &second,
        json!({"@type":"foundChatMessages","messages":found}),
    );
    assert_eq!(app.store.search_results.len(), 50);
    assert_eq!(app.store.search_results[0].id, 100);
    interaction::perform_target(&mut app, &worker, ui::Target::Message(100));
    assert_eq!(request(&commands)["from_message_id"], 100);
}

#[test]
fn global_message_search_debounces_rejects_stale_and_opens_cross_chat_context() {
    let mut app = live_app();
    let (worker, commands) = TdWorker::test_pair();
    let now = Instant::now();
    app.quick_switcher = Some(QuickSwitcher {
        query: "old".into(),
        global_messages: true,
        ..Default::default()
    });
    app.service_global_search(&worker, now);
    app.service_global_search(&worker, now + Duration::from_millis(249));
    assert!(commands.try_recv().is_err());
    app.service_global_search(&worker, now + Duration::from_millis(250));
    let first = request(&commands);
    assert_eq!(first["@type"], "searchMessages");
    app.quick_switcher.as_mut().unwrap().query = "new".into();
    app.service_global_search(&worker, now + Duration::from_millis(300));
    assert!(
        !deliver(
            &mut app,
            &first,
            json!({"@type":"foundMessages","messages":[message(2,10)]})
        )
        .1
    );
    assert!(app.quick_entries().is_empty());
    app.service_global_search(&worker, now + Duration::from_millis(550));
    let second = request(&commands);
    assert_eq!(second["query"], "new");
    let messages: Vec<_> = (100..145).map(|id| message(2, id)).collect();
    deliver(
        &mut app,
        &second,
        json!({"@type":"foundMessages","messages":messages}),
    );
    assert_eq!(app.quick_entries().len(), 32);
    interaction::perform_target(&mut app, &worker, ui::Target::GlobalSearchHit(2, 100));
    assert_eq!(app.store.active_chat, Some(2));
    let mut sent = Vec::new();
    while let Ok(TdCommand::Request(command)) = commands.try_recv() {
        sent.push(command);
    }
    assert!(
        sent.iter()
            .any(|command| command["@type"] == "openChat" && command["chat_id"] == 2)
    );
    let jump = sent.last().unwrap();
    assert_eq!(jump["from_message_id"], 100);
    deliver(
        &mut app,
        jump,
        json!({"@type":"messages","messages":[message(2,100),message(2,99)]}),
    );
    assert!(app.store.context_window);
    assert_eq!(app.selected_message, Some(100));
}

#[test]
fn custom_emoji_reactions_render_and_toggle_and_empty_all_search_is_ignored() {
    let mut app = App::with_parts(
        crate::auth::AuthFlow::empty(),
        crate::media::MediaManager::new(),
    );
    let (worker, commands) = TdWorker::test_pair();
    app.store
        .apply(&json!({"@type":"updateNewChat","chat":{"id":1,"title":"测试"}}));
    app.store.open(1);
    app.store.apply(&json!({
        "@type": "updateNewMessage",
        "message": {
            "id": 10,
            "chat_id": 1,
            "is_outgoing": false,
            "content": {"@type": "messageText", "text": {"text": "hi"}},
            "interaction_info": {
                "reactions": {
                    "reactions": [{
                        "type": {"@type": "reactionTypeCustomEmoji", "custom_emoji_id": "555"},
                        "total_count": 2,
                        "is_chosen": true
                    }]
                }
            }
        }
    }));
    let reaction = &app.store.messages[0].info.extras().reactions[0];
    assert_eq!(reaction.emoji, "✦");
    assert_eq!(reaction.custom_emoji_id, Some(555));
    assert!(reaction.chosen);
    interaction::perform_target(&mut app, &worker, ui::Target::Reaction(10, 0));
    let req = request(&commands);
    assert_eq!(req["@type"], "removeMessageReaction");
    assert_eq!(req["reaction_type"]["@type"], "reactionTypeCustomEmoji");
    assert_eq!(req["reaction_type"]["custom_emoji_id"], "555");

    // Empty search is ignored for MediaFilter::All but allowed for Photo.
    app.input_mode = crate::InputMode::Search;
    app.draft.clear();
    app.parity.filter = crate::parity::MediaFilter::All;
    assert!(app.submit_input().is_none());
    app.parity.filter = crate::parity::MediaFilter::Photo;
    let search_req = app.submit_input().expect("photo filter allows empty query");
    assert_eq!(search_req["filter"]["@type"], "searchMessagesFilterPhoto");
}

#[test]
fn forum_topics_are_bounded_sorted_and_scope_history_live_messages_and_sends() {
    let mut app = live_app();
    app.store.chat_mut_by_id(1).unwrap().is_forum = true;
    let (worker, commands) = TdWorker::test_pair();
    app.show_topics = true;
    app.request_forum_topics(&worker, 1);
    let old = request(&commands);
    app.request_forum_topics(&worker, 1);
    let list = request(&commands);
    assert!(!deliver(&mut app, &old, json!({"@type":"forumTopics","topics":[]})).1);
    let topics: Vec<_> = (1..70)
        .map(|id| {
            json!({
                "info":{"forum_topic_id":id,"name":format!("话题 {id}")},"order":id.to_string(),
                "is_pinned":id == 11
            })
        })
        .collect();
    deliver(
        &mut app,
        &list,
        json!({"@type":"forumTopics","topics":topics}),
    );
    let topics = &app.store.chat(1).unwrap().topics;
    assert_eq!(topics.len(), 64);
    assert_eq!((topics[0].thread_id, topics[1].thread_id), (11, 64));
    app.active_thread = Some(crate::ThreadView {
        source_chat: 1,
        post_id: 99,
        thread_id: 0,
        discussion_chat: None,
        title: String::new(),
    });
    interaction::perform_target(&mut app, &worker, ui::Target::TopicEntry(0));
    assert!(app.active_thread.is_none());
    let history = request(&commands);
    assert_eq!(history["@type"], "getForumTopicHistory");
    assert_eq!(history["forum_topic_id"], 11);
    let forum_message = |msg, topic| {
        let mut value = message(1, msg);
        value["topic_id"] = json!({"@type":"messageTopicForum","forum_topic_id":topic});
        value
    };
    deliver(
        &mut app,
        &history,
        json!({"@type":"messages","messages":[forum_message(200,12),forum_message(100,11)]}),
    );
    assert_eq!(
        app.store.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
        [100]
    );
    app.apply(TdEvent::Update(
        json!({"@type":"updateNewMessage","message":forum_message(101,12)}),
    ));
    app.apply(TdEvent::Update(
        json!({"@type":"updateNewMessage","message":forum_message(102,11)}),
    ));
    assert_eq!(
        app.store.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
        [100, 102]
    );
    let older = app.load_older().unwrap();
    assert_eq!(older["@type"], "getForumTopicHistory");
    assert_eq!(older["from_message_id"], 100);
    app.input_mode = InputMode::Send;
    app.draft = "话题消息".into();
    assert_eq!(
        app.submit_input().unwrap()["topic_id"],
        json!({"@type":"messageTopicForum","forum_topic_id":11})
    );
    app.reset_draft_snapshot();
    app.exit_forum_topic(&worker);
    assert_eq!(request(&commands)["@type"], "getChatHistory");
    assert!(app.store.chat(1).unwrap().active_topic.is_none());
    assert!(
        !deliver(
            &mut app,
            &older,
            json!({"@type":"messages","messages":[forum_message(90,11)]})
        )
        .1
    );
}
