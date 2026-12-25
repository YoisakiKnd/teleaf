#![cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};
use teleaf_core::{
    Command::*, CoreDelta as D, CoreEngine, CoreState, InputMode, LifecycleEvent::*, NotifyCommand,
    PlatformHost, WakeHandle, host::ClipboardPayload, parity::MediaFilter,
};

struct Wake(Sender<()>);
impl WakeHandle for Wake {
    fn wake(&self) {
        let _ = self.0.send(());
    }
}
struct Host(Arc<Wake>, Option<PathBuf>);
impl PlatformHost for Host {
    fn data_dir(&self) -> Result<PathBuf, String> {
        Ok(self.1.clone().expect("demo must not open an account"))
    }
    fn open_url(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn open_file(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
    fn read_clipboard(&self) -> Result<ClipboardPayload, String> {
        Err("empty".into())
    }
    fn write_clipboard_text(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn send_notification(&self, _: NotifyCommand) {
        panic!("demo must not notify")
    }
    fn waker(&self) -> Arc<dyn WakeHandle> {
        self.0.clone()
    }
}

// Do not poll the engine: each iteration requires a published event or timer.
fn until(engine: &mut CoreEngine, wakes: &Receiver<()>, ready: impl Fn(&CoreEngine) -> bool) -> D {
    let limit = Instant::now() + Duration::from_secs(10);
    let mut delta = D::default();
    while !ready(engine) {
        let deadline = engine.next_deadline().unwrap_or(limit).min(limit);
        let _ = wakes.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        assert!(
            Instant::now() < limit,
            "no wake or deadline for pending transition"
        );
        delta |= engine.tick(Instant::now());
    }
    delta
}
fn has_text(s: &CoreState, text: &str) -> bool {
    s.store.messages.iter().any(|m| m.text == text)
}

#[test]
fn demo_session_runs_entirely_on_wakes_and_one_shot_deadlines() {
    let (tx, rx) = mpsc::channel();
    let mut engine = CoreEngine::new(true, Arc::new(Host(Arc::new(Wake(tx)), None))).unwrap();
    assert!(!engine.owns_session_lock());
    let delta = until(&mut engine, &rx, |e| {
        e.state().auth.state == "authorizationStateReady"
    });
    assert!(delta.contains(D::AUTH | D::CHAT_LIST | D::CONNECTION));
    assert!(engine.state().store.chat_ids().count() >= 3);
    let now = Instant::now;
    assert!(
        engine
            .dispatch(SelectChat(1), now())
            .contains(D::ACTIVE_CHAT)
    );
    until(&mut engine, &rx, |e| {
        !e.state().history_loading && !e.state().store.messages.is_empty()
    });
    let generation = engine.state().timeline_generation;
    let edit = engine.dispatch(SetDraft("headless hello".into()), now());
    assert!(edit.contains(D::COMPOSER));
    assert!(!edit.contains(D::CHAT_LIST));
    engine.dispatch(SendText, now());
    until(&mut engine, &rx, |e| has_text(e.state(), "headless hello"));
    assert!(engine.state().timeline_generation > generation);
    let sent = engine.state().store.messages.last().unwrap().id;
    engine.dispatch(SetInputMode(InputMode::Reply(sent)), now());
    engine.dispatch(SetDraft("headless reply".into()), now());
    engine.dispatch(SendText, now());
    until(&mut engine, &rx, |e| has_text(e.state(), "headless reply"));
    assert_eq!(
        engine
            .state()
            .store
            .messages
            .last()
            .unwrap()
            .info
            .extras()
            .reply
            .as_ref()
            .unwrap()
            .message_id,
        sent
    );
    for chosen in [true, false] {
        engine.dispatch(
            ToggleReaction {
                message_id: sent,
                emoji: "👍".into(),
            },
            now(),
        );
        let m = engine
            .state()
            .store
            .messages
            .iter()
            .find(|m| m.id == sent)
            .unwrap();
        assert_eq!(m.info.extras().reactions.iter().any(|r| r.chosen), chosen);
    }
    engine.dispatch(OpenQuickSwitcher, now());
    engine.dispatch(
        SetQuickSwitchQuery {
            query: "小林".into(),
            global_messages: false,
        },
        now(),
    );
    assert!(engine.state().quick_entries().iter().any(|r| r.0 == 2));
    let start = now();
    engine.dispatch(
        SetQuickSwitchQuery {
            query: "headless".into(),
            global_messages: true,
        },
        start,
    );
    assert_eq!(
        engine.next_deadline(),
        Some(start + Duration::from_millis(250))
    );
    until(&mut engine, &rx, |e| e.state().global_hit_key(0).is_some());
    engine.dispatch(CloseOverlays, now());
    engine.dispatch(
        SearchChat {
            query: "headless".into(),
            filter: MediaFilter::All,
        },
        now(),
    );
    until(&mut engine, &rx, |e| {
        e.state().store.search_results.len() == 2
    });
    engine.dispatch(ClearSearch, now());
    assert!(engine.state().store.search_results.is_empty());
    engine.dispatch(OpenMediaPreview(2), now());
    let delta = until(&mut engine, &rx, |e| {
        e.decoded_images().any(|(key, _)| key.3.preview)
    });
    assert!(delta.contains(D::MEDIA_READY));
    let (key, img) = engine.decoded_images().next().unwrap();
    assert!(std::ptr::eq(img, engine.decoded_image(key).unwrap()));
    let start = now();
    engine.dispatch(SetDraft("saved on background".into()), start);
    assert_eq!(
        engine.next_deadline(),
        Some(start + Duration::from_millis(1500))
    );
    assert!(!engine.state().draft_pending());
    engine.on_lifecycle(Background, now());
    assert!(engine.state().draft_pending());
    assert_eq!(engine.next_deadline(), None);
    assert_eq!(engine.state().draft, "saved on background");
    assert!(!engine.state().window_focused);
    assert_eq!(engine.decoded_images().count(), 0);
    until(&mut engine, &rx, |e| !e.state().draft_pending());
    assert_eq!(engine.decoded_images().count(), 0);
    engine.on_lifecycle(Foreground, now());
    engine.on_lifecycle(FocusLost, now());
    assert!(!engine.state().window_focused);
    engine.on_lifecycle(FocusGained, now());
    assert!(engine.state().window_focused);
    engine.dispatch(CloseMediaPreview, now());
    engine.on_lifecycle(LowMemory, now());
    assert!(engine.decoded_image(key).is_none());
    assert_eq!(engine.next_deadline(), None);
}

#[test]
fn occupied_account_is_rejected_before_starting_tdlib() {
    use teleaf_core::lock::SessionLock;
    let path = std::env::temp_dir().join(format!("teleaf-engine-lock-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let lock = SessionLock::acquire(&path).unwrap();
    let (tx, rx) = mpsc::channel();
    let host = Host(Arc::new(Wake(tx)), Some(path.clone()));
    let Err(err) = CoreEngine::new(false, Arc::new(host)) else {
        panic!("second session started")
    };
    assert!(err.contains("TG_DATA_DIR"));
    assert!(rx.try_recv().is_err());
    drop(lock);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn delta_combines_independent_projections() {
    let mut delta = D::default();
    assert!(delta.is_empty());
    delta |= D::AUTH | D::CHAT_LIST;
    assert!(!delta.contains(D::AUTH | D::TIMELINE));
    assert_eq!(
        delta
            | D::CONNECTION
            | D::ACTIVE_CHAT
            | D::TIMELINE
            | D::COMPOSER
            | D::MEDIA_READY
            | D::CHAT_INFO
            | D::OVERLAY
            | D::NOTICE
            | D::SETTINGS
            | D::AVATARS
            | D::FILES,
        D::ALL
    );
}
