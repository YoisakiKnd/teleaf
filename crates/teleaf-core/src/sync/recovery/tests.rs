use super::*;
use crate::{
    auth::AuthFlow,
    config::Config,
    store::MessageScope::{Discussion, Forum},
    tdlib::{TdCommand, TdEvent},
};
use std::time::Duration;

struct Sandbox(PathBuf);
impl Sandbox {
    fn new() -> Self {
        let dir = config::temporary_dir();
        Config::save_credentials_at(dir.clone(), "123", &"a".repeat(32)).unwrap();
        Self(dir)
    }
    fn open(&self) -> CoreState {
        open(&self.0, 44)
    }
    fn path(&self) -> PathBuf {
        self.0.join("teleaf-drafts-44.bin")
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn session(dir: &Path) -> CoreState {
    let mut app = crate::fixture();
    app.auth = AuthFlow::new_at(dir);
    app.demo = false;
    app.composer_focus = false;
    app.auth.state = "authorizationStateReady".into();
    app.store.active_chat = Some(1);
    app.reset_draft_snapshot();
    app
}
fn open(dir: &Path, owner: i64) -> CoreState {
    let mut app = session(dir);
    let (worker, rx) = TdWorker::test_pair();
    app.start_recovery(&worker);
    let TdCommand::Request(req) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(req["@type"], "getMe");
    assert!(
        app.apply(TdEvent::Update(
            json!({"@type":"user","id":owner,"@extra":req["@extra"]})
        ))
        .0
        .is_none()
    );
    assert!(rx.try_recv().is_err());
    app
}
fn type_text(app: &mut CoreState, text: &str) {
    app.input_mode = InputMode::Send;
    app.draft = text.to_owned();
    app.observe_draft(Instant::now());
}
fn save(app: &mut CoreState) {
    assert!(!app.checkpoint_drafts(Instant::now(), true));
}
fn logout(app: &mut CoreState) {
    app.apply(TdEvent::Update(json!({"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateLoggingOut"}})));
}

#[test]
fn recovery_after_abrupt_exit_is_manual_scoped_and_never_auto_syncs() {
    const CHILD: &str = "TELEAF_TEST_CHILD_RECOVERY";
    const SECRET: &str = "||仅保存在本地的草稿||";
    if let Some(dir) = std::env::var_os(CHILD) {
        let mut app = open(Path::new(&dir), 44);
        app.store.message_scope = Some(Forum(7));
        app.input_mode = InputMode::Reply(123);
        app.reply_quote = Some("private quote".into());
        app.draft = SECRET.into();
        app.draft_cursor = 2;
        let now = Instant::now();
        app.observe_draft(now);
        assert_eq!(
            app.next_sync_deadline(false),
            Some(now + Duration::from_millis(400))
        );
        assert!(!app.checkpoint_drafts(now + Duration::from_millis(400), false));
        assert!(app.sync.recovery.finish_write(true));
        // Parent kills us after the first committed snapshot, before the next
        // debounce or any TDLib/exit flush. Timeout avoids an orphan on error.
        app.draft.push('!');
        app.observe_draft(now + Duration::from_millis(401));
        fs::write(Path::new(&dir).join("ready"), []).unwrap();
        std::thread::sleep(Duration::from_secs(20));
        panic!("child not terminated");
    }
    let dir = Sandbox::new();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", std::thread::current().name().unwrap()])
        .env(CHILD, &dir.0)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !dir.0.join("ready").exists() && Instant::now() < deadline {
        assert!(child.try_wait().unwrap().is_none(), "child exited early");
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    assert!(dir.0.join("ready").exists());
    let bytes = fs::read(dir.path()).unwrap();
    for secret in [SECRET, "private quote"] {
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(dir.path()).unwrap().permissions().mode() & 0o077,
            0
        );
    }
    fs::write(dir.path().with_extension("tmp"), [0, 1, 2]).unwrap();
    let mut app = dir.open();
    assert!(!dir.path().with_extension("tmp").exists());
    assert!(!app.has_failed_draft());
    app.store.message_scope = Some(Discussion(7));
    assert!(!app.has_failed_draft());
    app.store.message_scope = Some(Forum(7));
    assert!(app.has_recovery());
    assert!(app.draft.is_empty());
    assert!(app.recover_failed_draft());
    assert_eq!(app.draft, SECRET);
    assert_eq!(app.reply_quote.as_deref(), Some("private quote"));
    assert_eq!(app.draft_cursor, 2);
    assert_eq!(app.input_mode, InputMode::Reply(123));
    assert!(app.flush_draft(Instant::now(), true).is_none());
    app.composer_focus = false;
    app.accept_cloud_draft(
        (1, Some(Forum(7))),
        &json!({"input_message_text":{"text":{"text":"different"}}}),
    );
    assert_eq!(app.draft, SECRET);
    save(&mut app);
    assert!(dir.path().is_file());
    app.draft.push('!');
    let req = app.flush_draft(Instant::now(), true).unwrap();
    assert_eq!(req["@type"], "setChatDraftMessage");
    app.receive_sync(&json!({"@type":"ok","@extra":req["@extra"]}));
    save(&mut app);
    assert!(!dir.path().exists());
}

#[test]
fn recovery_unknown_send_does_not_replay_or_replace_new_input() {
    let dir = Sandbox::new();
    let (worker, rx) = TdWorker::test_pair();
    let mut app = dir.open();
    type_text(&mut app, "already submitted");
    assert!(crate::submit_composer(&mut app, &worker));
    let TdCommand::Request(req) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(req["@type"], "sendMessage");
    save(&mut app);
    let mut restarted = dir.open();
    assert!(restarted.recovery_label().contains("结果未知"));
    type_text(&mut restarted, "new input");
    assert!(!restarted.recover_failed_draft());
    assert_eq!(restarted.draft, "new input");
    restarted.draft.clear();
    assert!(restarted.recover_failed_draft());
    assert_eq!(restarted.draft, "already submitted");
    assert!(restarted.notice_error);
    assert!(!restarted.resume_drafts());
    restarted.finish_session(&worker, Instant::now());
    assert!(rx.try_recv().is_err());
    assert!(dir.open().recovery_label().contains("结果未知"));
    app.receive_sync(&json!({"@type":"message","id":17,"@extra":req["@extra"]}));
    save(&mut app);
    assert!(!dir.path().exists());
}

#[test]
fn recovery_wrong_owner_key_corruption_and_logout_fail_closed() {
    let dir = Sandbox::new();
    let mut app = dir.open();
    type_text(&mut app, "owner A");
    save(&mut app);
    fs::copy(dir.path(), dir.0.join("teleaf-drafts-99.bin")).unwrap();
    let other = open(&dir.0, 99);
    assert!(!other.has_recovery() && other.notice_error);
    let dir2 = Sandbox::new();
    fs::copy(dir.path(), dir2.path()).unwrap();
    assert!(!dir2.open().has_recovery());
    let original = fs::read(dir.path()).unwrap();
    let mut damaged = original.clone();
    *damaged.last_mut().unwrap() ^= 1;
    for bad in [damaged, vec![0; 6], vec![0; MAX_FILE as usize + 1]] {
        fs::write(dir.path(), &bad).unwrap();
        let mut reopened = dir.open();
        assert!(!reopened.has_recovery() && reopened.notice_error);
        type_text(&mut reopened, "do not overwrite");
        save(&mut reopened);
        assert_eq!(fs::read(dir.path()).unwrap(), bad);
    }
    logout(&mut dir.open());
    assert!(!dir.path().exists());
    fs::write(dir.path(), original).unwrap();
    let mut app = dir.open();
    assert!(app.has_recovery());
    type_text(&mut app, "logout with write in flight");
    app.checkpoint_drafts(Instant::now() + Duration::from_secs(1), false);
    logout(&mut app);
    assert!(!app.has_recovery() && app.draft.is_empty());
    assert!(!dir.path().exists() && !dir.path().with_extension("tmp").exists());
}

#[test]
fn recovery_coalesces_writes_and_preserves_only_unsynced_scopes() {
    let dir = Sandbox::new();
    let mut app = dir.open();
    type_text(&mut app, "first");
    app.checkpoint_drafts(Instant::now() + Duration::from_secs(1), false);
    type_text(&mut app, "second");
    assert!(app.sync.recovery.next_deadline().is_none());
    save(&mut app);
    let mut reopened = dir.open();
    assert_eq!(reopened.sync.recovery.recovered[0].draft.text, "second");
    reopened.accept_cloud_draft(
        (1, None),
        &json!({"input_message_text":{"text":{"text":"remote version"}}}),
    );
    assert!(!reopened.recover_failed_draft());
    assert_eq!(reopened.draft, "remote version");
    reopened.discard_checkpoint();
    save(&mut reopened);
    assert!(!dir.path().exists());
    type_text(&mut app, "again");
    save(&mut app);
    let mut reopened = dir.open();
    reopened.accept_cloud_draft(
        (1, None),
        &json!({"input_message_text":{"text":{"text":"again"}}}),
    );
    assert!(!reopened.has_recovery());
    save(&mut reopened);
    assert!(!dir.path().exists());
    type_text(&mut app, "clear");
    save(&mut app);
    type_text(&mut app, "");
    save(&mut app);
    assert!(!dir.path().exists());
}

#[test]
fn recovery_submitted_edit_keeps_target_without_sending_or_syncing() {
    let dir = Sandbox::new();
    let (worker, rx) = TdWorker::test_pair();
    let mut app = dir.open();
    app.input_mode = InputMode::Edit(2);
    app.draft = "edited".into();
    assert!(crate::submit_composer(&mut app, &worker));
    let TdCommand::Request(req) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(req["@type"], "editMessageText");
    save(&mut app);
    let mut restarted = dir.open();
    assert!(restarted.recover_failed_draft());
    assert_eq!(restarted.input_mode, InputMode::Edit(2));
    restarted.draft.push('!');
    restarted.finish_session(&worker, Instant::now());
    assert!(rx.try_recv().is_err());
    let mut app = dir.open();
    assert!(app.recover_failed_draft());
    assert_eq!(app.draft, "edited!");
    interaction::finish_input(&mut app);
    app.observe_draft(Instant::now());
    save(&mut app);
    assert!(!dir.path().exists());
}

#[test]
fn recovery_waits_for_live_owner_and_logout_invalidates_late_responses() {
    let dir = Sandbox::new();
    let mut app = session(&dir.0);
    let (worker, rx) = TdWorker::test_pair();
    app.start_recovery(&worker);
    let TdCommand::Request(req) = rx.try_recv().unwrap() else {
        panic!()
    };
    type_text(&mut app, "not identified");
    save(&mut app);
    assert!(!dir.path().exists());
    app.apply(TdEvent::Update(
        json!({"@type":"user","id":44,"@extra":"draft-owner:bad"}),
    ));
    save(&mut app);
    assert!(!dir.path().exists());
    fs::write(dir.path(), [0; 12]).unwrap();
    let unrelated = dir.0.join("teleaf-drafts-44.bin.bak");
    fs::write(&unrelated, []).unwrap();
    logout(&mut app);
    assert!(unrelated.exists());
    assert!(!dir.path().exists());
    app.auth.state = "authorizationStateReady".into();
    app.apply(TdEvent::Update(
        json!({"@type":"user","id":44,"@extra":req["@extra"]}),
    ));
    type_text(&mut app, "not identified either");
    save(&mut app);
    assert!(!dir.path().exists());
}

#[test]
fn recovery_limits_exclude_search_and_attachments() {
    let dir = Sandbox::new();
    let mut app = dir.open();
    let (worker, _rx) = TdWorker::test_pair();
    for i in 1..=20 {
        app.open_forum_topic(&worker, 1, i, i.to_string());
        type_text(&mut app, &"x".repeat(65536));
    }
    save(&mut app);
    let mut restarted = dir.open();
    assert_eq!(restarted.sync.recovery.recovered.len(), 8);
    restarted.store.message_scope = Some(Forum(20));
    assert!(restarted.has_recovery());
    restarted.store.message_scope = Some(Forum(1));
    assert!(!restarted.has_recovery());
    logout(&mut restarted);
    let mut clean = dir.open();
    clean.input_mode = InputMode::Search;
    clean.draft = "not a draft".into();
    clean.attachments = Some(crate::attachments::Picker::new(false, None));
    clean.observe_draft(Instant::now());
    save(&mut clean);
    assert!(!dir.path().exists());
}
