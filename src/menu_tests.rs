use crate::{
    TdWorker, interaction,
    menu::*,
    tdlib::{TdCommand, TdEvent},
    ui::Action,
};
use serde_json::{Value, json};
fn request(receiver: &std::sync::mpsc::Receiver<TdCommand>) -> Value {
    let TdCommand::Request(value) = receiver.try_recv().unwrap() else {
        panic!("request");
    };
    value
}

fn response(request: &Value, edit: bool, delete: bool, forward: bool) -> Value {
    json!({"@type":"messageProperties", "@extra":request["@extra"],
            "can_be_edited":edit, "can_be_deleted_for_all_users":delete, "can_be_forwarded":forward})
}

#[test]
fn escape_cancels_pending_action_and_permission_error_stays_out_of_login() {
    let mut app = crate::ui::tests::fixture();
    app.demo = false;
    let (worker, requests) = TdWorker::test_pair();
    interaction::perform(&mut app, &worker, Action::Delete);
    let check = request(&requests);
    crate::handle_ready_key(&mut app, &worker, crossterm::event::KeyCode::Esc);
    app.apply(TdEvent::Update(response(&check, false, true, true)));
    assert!(!complete_pending(&mut app, &worker));
    assert!(app.confirm_delete.is_none());
    open_message(&mut app, &worker);
    let check = request(&requests);
    app.apply(TdEvent::Update(
        json!({"@type":"error","code":400,"message":"test", "@extra":check["@extra"]}),
    ));
    assert!(!app.auth.is_error);
    assert!(app.notice.as_deref().unwrap().contains("权限"));
    assert!(permissions(&app).is_none());
    interaction::perform(&mut app, &worker, Action::Delete);
    assert_eq!(request(&requests)["@type"], "getMessageProperties");
}
