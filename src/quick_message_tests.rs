use crate::{
    App, InputMode, KeyCode, TdWorker, interaction, menu,
    tdlib::{TdCommand, TdEvent},
    ui::Action,
};
use serde_json::{Value, json};
use std::sync::mpsc::Receiver;
fn request(receiver: &Receiver<TdCommand>) -> Value {
    let TdCommand::Request(value) = receiver.try_recv().expect("request") else {
        panic!("request")
    };
    value
}

fn response(app: &mut App, request: &Value, mut value: Value) -> Option<Value> {
    value["@extra"] = request["@extra"].clone();
    app.apply(TdEvent::Update(value)).0
}

#[test]
fn escape_selection_changes_and_stale_responses_cannot_finish_save_preparation() {
    for cancel in 0..4 {
        let mut app = crate::ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        interaction::perform(&mut app, &worker, Action::SaveMessage);
        let me = request(&requests);
        let chat = response(&mut app, &me, json!({"@type":"user","id":777})).unwrap();
        match cancel {
            0 => {
                crate::handle_ready_key(&mut app, &worker, KeyCode::Esc);
            }
            1 => {
                app.selected_message = Some(1);
            }
            2 => {
                app.selected_chat = Some(2);
                app.open_selected();
            }
            _ => app.close_overlays(),
        }
        assert!(response(&mut app, &chat, json!({"@type":"chat","id":888})).is_none());
        assert!(requests.try_recv().is_err());
        assert!(!app.quick_message.is_pending());
    }
    let mut app = crate::ui::tests::fixture();
    let (worker, requests) = TdWorker::test_pair();
    interaction::perform(&mut app, &worker, Action::SaveMessage);
    let old = request(&requests);
    app.close_overlays();
    interaction::perform(&mut app, &worker, Action::SaveMessage);
    let current = request(&requests);
    assert!(response(&mut app, &old, json!({"@type":"user","id":777})).is_none());
    assert!(response(&mut app, &current, json!({"@type":"user","id":777})).is_some());
}

#[test]
fn shortcuts_in_composer_are_text_but_menu_actions_preserve_reply_draft() {
    let mut app = crate::ui::tests::fixture();
    let (worker, requests) = TdWorker::test_pair();
    app.input_mode = InputMode::Reply(1);
    app.composer_focus = true;
    app.draft_cursor = 0;
    crate::handle_ready_key(&mut app, &worker, KeyCode::Char('S'));
    crate::handle_ready_key(&mut app, &worker, KeyCode::Char('D'));
    assert_eq!(app.draft, "SD");
    assert!(requests.try_recv().is_err());
    menu::open_message(&mut app, &worker);
    assert!(menu::execute(&mut app, &worker, Action::Repeat));
    assert_eq!(request(&requests)["send_copy"], true);
    assert_eq!(app.draft, "SD");
    assert!(app.input_mode == InputMode::Reply(1));
    assert!(!menu::execute(&mut app, &worker, Action::SaveMessage));
}
