pub use teleaf_core::demo;
pub(crate) use teleaf_core::{
    animation, attachments, calendar, config, instant_view, qr, resample, store, tdlib,
};

mod cli;
mod clipboard;
mod interaction;
mod media;
mod notifications;
mod selection;
mod terminal;
mod text;
mod theme;
mod ui;

use std::collections::{HashMap, VecDeque};
use std::io::{self, Stdout};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, Event, KeyCode,
    KeyEventKind, KeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{
    BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen,
    disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
#[cfg(test)]
use serde_json::{Value, json};

#[cfg(test)]
use auth::AuthFlow;
use media::MediaManager;

#[cfg(test)]
use tdlib::TdEvent;
use tdlib::TdWorker;
use ui::ActiveOverlay;

use teleaf_core::{
    CoreState, InputMode, accepts_drop,
    host::{self, PlatformHost},
    menu, parity, proxy, send_request, start_clipboard_paste, stickers,
};
#[cfg(test)]
use teleaf_core::{
    LinkPicker, QuickSwitcher, ThreadView, accept_clipboard, actions, auth, operations,
};
#[cfg(test)]
mod menu_tests;
#[cfg(test)]
mod quick_message_tests;
#[cfg(test)]
mod sync_tests;
const MOUSE_CAPTURE: &str = "\x1b[?1003l\x1b[?1000h\x1b[?1002h\x1b[?1006h";
const MOUSE_RELEASE: &str = "\x1b[?1006l\x1b[?1015l\x1b[?1003l\x1b[?1002l\x1b[?1000l";

fn disable_mouse_capture(writer: &mut impl io::Write) -> io::Result<()> {
    // Disable only mouse reporting; keep raw keyboard input and resize events.
    #[cfg(windows)]
    terminal::disable_console_mouse()?;
    execute!(writer, crossterm::style::Print(MOUSE_RELEASE))
}

fn enable_mouse_capture(writer: &mut impl io::Write) -> io::Result<()> {
    #[cfg(windows)]
    {
        terminal::enable_console_vt_output();
        execute!(writer, crossterm::event::EnableMouseCapture)?;
    }
    // A single-mode terminal must receive the final enable AFTER disabling 1003.
    execute!(writer, crossterm::style::Print(MOUSE_CAPTURE))?;
    writer.flush()
}

static TERMINAL_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn restore_terminal() {
    if TERMINAL_ACTIVE.swap(false, std::sync::atomic::Ordering::AcqRel) {
        let _ = execute!(
            io::stdout(),
            EndSynchronizedUpdate,
            DisableBracketedPaste,
            crossterm::event::DisableFocusChange,
            DisableMouseCapture,
            crossterm::style::Print(MOUSE_RELEASE),
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        // Windows mouse cleanup can restore the raw keyboard flags.
        let _ = disable_raw_mode();
    }
}
struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    fn new() -> io::Result<Self> {
        enable_raw_mode()?;
        TERMINAL_ACTIVE.store(true, std::sync::atomic::Ordering::Release);
        let mut stdout = io::stdout();
        if let Err(error) = execute!(
            stdout,
            EnterAlternateScreen,
            EnableBracketedPaste,
            crossterm::event::EnableFocusChange
        )
        .and_then(|_| enable_mouse_capture(&mut stdout))
        {
            restore_terminal();
            return Err(error);
        }

        match Terminal::new(CrosstermBackend::new(stdout)) {
            Ok(terminal) => Ok(Self { terminal }),
            Err(error) => {
                restore_terminal();
                Err(error)
            }
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

struct WakeSignal {
    notified: Mutex<bool>,
    condvar: Condvar,
}

#[derive(Clone)]
struct TuiWaker(Arc<WakeSignal>);

impl TuiWaker {
    fn new() -> Self {
        Self(Arc::new(WakeSignal {
            notified: Mutex::new(false),
            condvar: Condvar::new(),
        }))
    }

    fn notify(&self) {
        let mut notified = self.0.notified.lock().unwrap();
        if !*notified {
            *notified = true;
            self.0.condvar.notify_one();
        }
    }

    fn clear(&self) {
        *self.0.notified.lock().unwrap() = false;
    }

    /// Block until `notify()` is called or `deadline` expires (`None` sleeps
    /// indefinitely with zero polling).
    fn wait(&self, deadline: Option<Instant>) {
        let mut notified = self.0.notified.lock().unwrap();
        while !*notified {
            match deadline {
                Some(at) => {
                    let remaining = at.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let (guard, timeout) =
                        self.0.condvar.wait_timeout(notified, remaining).unwrap();
                    notified = guard;
                    if timeout.timed_out() {
                        break;
                    }
                }
                None => {
                    notified = self.0.condvar.wait(notified).unwrap();
                }
            }
        }
        *notified = false;
    }
}

impl host::WakeHandle for TuiWaker {
    fn wake(&self) {
        self.notify();
    }
}

impl std::task::Wake for TuiWaker {
    fn wake(self: Arc<Self>) {
        self.notify();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.notify();
    }
}

struct TuiHost {
    notifications: Arc<Mutex<notifications::State>>,
    waker: Arc<TuiWaker>,
}
impl PlatformHost for TuiHost {
    fn data_dir(&self) -> Result<std::path::PathBuf, String> {
        config::Config::data_dir()
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        open_url(url)
    }
    fn open_file(&self, path: &std::path::Path) -> Result<(), String> {
        launch_external(path).map_err(|e| e.to_string())
    }
    fn read_clipboard(&self) -> Result<host::ClipboardPayload, String> {
        clipboard::read(&Default::default())
    }
    fn read_clipboard_until(
        &self,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<host::ClipboardPayload, String> {
        clipboard::read(cancelled)
    }
    fn write_clipboard_text(&self, text: &str) -> Result<(), String> {
        interaction::copy(text)
    }
    fn send_notification(&self, cmd: host::NotifyCommand) {
        self.notifications.lock().unwrap().dispatch(cmd);
    }
    fn waker(&self) -> Arc<dyn host::WakeHandle> {
        self.waker.clone()
    }
}
#[derive(Default)]
struct Generations {
    folders: u64,
    list: Option<store::ChatList>,
    timeline: u64,
    chat: u64,
    preview: u64,
    selection: u64,
    overlay: u64,
}
struct App {
    pub(crate) core: CoreState,
    generations: Generations,
    notifications_transport: Arc<Mutex<notifications::State>>,
    media: MediaManager,
    composer_width: usize,
    timeline_rows: Vec<(i64, usize)>,
    timeline_heights: HashMap<i64, usize>,
    info_focus: Option<ui::Action>,
    settings_focus: Option<ui::Action>,
    info_scroll: u16,
    modal_scroll: u16,
    visible_messages: Vec<i64>,
    timeline_top: usize,
    timeline_max: usize,
    chat_offset: usize,
    folder_offset: usize,
    timeline_width: u16,
    chat_visible: usize,
    mouse_enabled: bool,
    visible_read_ids: Vec<i64>,
    selection: Option<selection::Selection>,
    drag: Option<interaction::Drag>,
    last_click: Option<(ui::Target, u16, u16, Instant)>,
    scrollbars: Vec<(ui::Pane, ratatui::layout::Rect, usize)>,
    mouse_press: Option<(crossterm::event::MouseButton, ui::Target)>,
    modal_visible: usize,
    hit_overlay: Option<ActiveOverlay>,
    hit_targets: Vec<(ratatui::layout::Rect, ui::Target)>,
}
impl std::ops::Deref for App {
    type Target = CoreState;
    fn deref(&self) -> &CoreState {
        &self.core
    }
}
impl std::ops::DerefMut for App {
    fn deref_mut(&mut self) -> &mut CoreState {
        &mut self.core
    }
}
impl App {
    #[cfg(test)]
    fn with_parts(auth: AuthFlow, media: MediaManager) -> Self {
        let transport = notifications::State::default();
        let policy = transport.policy();
        let notifications_transport = Arc::new(Mutex::new(transport));
        let mut core = CoreState::new(
            auth,
            Arc::new(TuiHost {
                notifications: notifications_transport.clone(),
                waker: Arc::new(TuiWaker::new()),
            }),
        );
        core.notifications = policy;
        Self::from_session(core, media, notifications_transport)
    }
    fn from_session(
        core: CoreState,
        media: MediaManager,
        notifications_transport: Arc<Mutex<notifications::State>>,
    ) -> Self {
        Self {
            generations: Generations {
                list: Some(core.store.selected_list),
                ..Default::default()
            },
            core,
            notifications_transport,
            media,
            composer_width: 40,
            timeline_rows: Vec::new(),
            timeline_heights: HashMap::new(),
            info_focus: None,
            settings_focus: None,
            info_scroll: 0,
            modal_scroll: 0,
            visible_messages: Vec::new(),
            timeline_top: 0,
            timeline_max: 0,
            chat_offset: 0,
            folder_offset: 0,
            timeline_width: 0,
            chat_visible: 1,
            mouse_enabled: true,
            visible_read_ids: Vec::new(),
            mouse_press: None,
            selection: None,
            drag: None,
            last_click: None,
            scrollbars: Vec::new(),
            modal_visible: 1,
            hit_overlay: None,
            hit_targets: Vec::new(),
        }
    }
    fn load_newer_near_bottom(&mut self, worker: &TdWorker) -> bool {
        self.timeline_max.saturating_sub(self.timeline_top) <= 3 && self.load_newer(worker)
    }
    fn sync_layout(&mut self) {
        let g = &mut self.generations;
        let state = &self.core;
        if g.folders != state.folders_generation {
            g.folders = state.folders_generation;
            self.folder_offset = 0;
        }
        if g.list != Some(state.store.selected_list) {
            g.list = Some(state.store.selected_list);
            self.chat_offset = 0;
            self.folder_offset = state
                .store
                .chat_lists()
                .iter()
                .position(|(list, _)| *list == state.store.selected_list)
                .unwrap_or(0);
        }
        if g.timeline != state.timeline_generation {
            g.timeline = state.timeline_generation;
            self.timeline_heights.clear();
        }
        if g.chat != state.chat_generation {
            g.chat = state.chat_generation;
            self.media.switch_chat();
            self.timeline_rows.clear();
            self.last_click = None;
        }
        if g.preview != state.preview_generation {
            g.preview = state.preview_generation;
            self.media.close_preview();
        }
        if g.selection != state.selection_generation {
            g.selection = state.selection_generation;
            self.selection = None;
            self.drag = None;
        }
        if g.overlay != state.overlay_generation {
            g.overlay = state.overlay_generation;
            self.modal_scroll = 0;
            if !state.show_settings {
                self.settings_focus = None;
            }
            if !state.show_chat_info || !state.chat_info_modal {
                self.info_focus = None;
            }
            self.hit_targets.clear();
            self.drag = None;
            self.mouse_press = None;
            self.media.last_error = None;
        }
    }
    fn set_terminal_focus(&mut self, focused: bool) -> bool {
        self.core.set_window_focus(focused, Instant::now())
            | (!focused && self.media.stop_all_animations())
    }
    fn close_overlays(&mut self) {
        self.core.close_overlays();
        self.sync_layout();
    }
    fn close_preview(&mut self) {
        self.core.close_preview();
        self.sync_layout();
    }
    #[cfg(test)]
    fn apply(&mut self, event: TdEvent) -> (Option<Value>, bool) {
        let result = self.core.apply(event);
        self.sync_layout();
        result
    }
}
fn paste_text(app: &mut App, text: &str) {
    let range = selection::range(app, selection::Source::Composer);
    let mut cleared = false;
    teleaf_core::paste_with(&mut app.core, text, |state| {
        cleared = true;
        if let Some(span) = range.filter(|s| !s.is_empty()) {
            state.draft_cursor = span.start;
            state.draft.replace_range(span, "");
        }
    });
    if cleared {
        app.selection = None;
    }
    app.sync_layout();
}
fn submit_composer(app: &mut App, worker: &TdWorker) -> bool {
    let changed = teleaf_core::submit_composer(app, worker);
    app.sync_layout();
    changed
}
use teleaf_core::track_presence;
fn render(terminal: &mut Terminal<CrosstermBackend<Stdout>>, app: &mut App) -> io::Result<()> {
    let synchronized = terminal::sync_output();
    if synchronized {
        execute!(terminal.backend_mut(), BeginSynchronizedUpdate)?;
    }
    let draw_result = terminal.draw(|frame| ui::draw(frame, app)).map(|_| ());
    let visible = std::mem::take(&mut app.visible_read_ids);
    if app
        .hit_targets
        .iter()
        .any(|(_, target)| *target == ui::Target::Panel(ui::Pane::Timeline))
    {
        app.core.record_viewport(
            visible,
            app.timeline_top >= app.timeline_max,
            Instant::now(),
        );
    } else {
        app.hide_viewport();
    }
    let end_result = if synchronized {
        execute!(terminal.backend_mut(), EndSynchronizedUpdate)
    } else {
        Ok(())
    };
    draw_result.and(end_result)
}

fn handle_settings_key(app: &mut App, worker: &TdWorker, code: KeyCode) {
    if app.parity.storage_confirmation {
        match code {
            KeyCode::Enter | KeyCode::Char('y') => app.confirm_storage_cleanup(worker),
            KeyCode::Esc | KeyCode::Char('n') => app.parity.storage_confirmation = false,
            _ => {}
        }
        return;
    }
    use ui::Action::*;
    let mut actions = vec![ApiSetup, OpenLink, ProxySettings];
    if app.auth.state == "authorizationStateReady" {
        actions.push(CleanStorage);
    }
    actions.extend([CycleTheme, ToggleMouse]);
    if notifications::supported() {
        actions.push(ToggleNotifications);
    }
    if app.auth.state == "authorizationStateReady" {
        if app.download_dir.is_some() {
            actions.push(ResetDownloads);
        }
        actions.push(Logout);
    }
    let page = app.modal_visible.saturating_sub(1).max(1) as u16;
    match code {
        KeyCode::Esc | KeyCode::Char('s') => app.close_overlays(),
        KeyCode::Char('t') => {
            interaction::perform(app, worker, ui::Action::CycleTheme);
        }
        KeyCode::Char('c') => {
            interaction::perform(app, worker, ui::Action::CleanStorage);
        }
        KeyCode::Char('p') => {
            interaction::perform(app, worker, ui::Action::ProxySettings);
        }
        KeyCode::Tab
        | KeyCode::BackTab
        | KeyCode::Left
        | KeyCode::Right
        | KeyCode::Up
        | KeyCode::Down => {
            let previous = app
                .settings_focus
                .and_then(|action| actions.iter().position(|a| *a == action));
            let backwards = matches!(code, KeyCode::BackTab | KeyCode::Left | KeyCode::Up);
            let index = previous.map_or(if backwards { actions.len() - 1 } else { 0 }, |index| {
                (index + if backwards { actions.len() - 1 } else { 1 }) % actions.len()
            });
            app.settings_focus = Some(actions[index]);
        }
        KeyCode::Enter | KeyCode::Char(' ') => {
            if let Some(action) = app.settings_focus {
                interaction::perform(app, worker, action);
            }
        }
        KeyCode::Char('j') => {
            app.modal_scroll = app.modal_scroll.saturating_add(1);
        }
        KeyCode::Char('k') => {
            app.modal_scroll = app.modal_scroll.saturating_sub(1);
        }
        KeyCode::PageDown => {
            app.modal_scroll = app.modal_scroll.saturating_add(page);
        }
        KeyCode::PageUp => {
            app.modal_scroll = app.modal_scroll.saturating_sub(page);
        }
        _ => {}
    }
}

fn handle_help_key(app: &mut App, code: KeyCode) {
    let page = app.modal_visible.saturating_sub(1).max(1) as u16;
    match code {
        KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('s') | KeyCode::F(1) => {
            app.close_overlays();
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.modal_scroll = app.modal_scroll.saturating_add(1);
        }
        KeyCode::Up | KeyCode::Char('k') => {
            app.modal_scroll = app.modal_scroll.saturating_sub(1);
        }
        KeyCode::PageDown => {
            app.modal_scroll = app.modal_scroll.saturating_add(page);
        }
        KeyCode::PageUp => {
            app.modal_scroll = app.modal_scroll.saturating_sub(page);
        }
        _ => {}
    }
}

fn handle_overlay_key(app: &mut App, worker: &TdWorker, code: KeyCode, overlay: ActiveOverlay) {
    use ActiveOverlay::*;
    match overlay {
        Choice => app.choice_key(worker, text::edit_key(code)),
        PollCreator => match code {
            KeyCode::Esc => app.dismiss_overlay(),
            KeyCode::Enter => {
                app.submit_poll_creator(worker);
            }
            _ => {}
        },
        Contacts | FolderEditor | ScheduledMessages | StoryViewer => {
            if code == KeyCode::Esc {
                app.dismiss_overlay();
            }
        }
        Proxy => {
            app.handle_proxy_key(worker, text::edit_key(code));
        }
        ChatInfo => {
            use ui::Action::*;
            let mut actions = vec![
                ToggleMute,
                TogglePin,
                Search,
                File,
                Archive,
                MarkUnread,
                MuteDuration,
            ];
            match app
                .store
                .active_chat
                .and_then(|id| app.store.chat(id))
                .and_then(|c| c.peer)
            {
                Some(store::ChatPeer::Private(_)) => actions.push(Block),
                Some(_) => actions.extend([Join, Leave]),
                None => {}
            }
            let action = match code {
                KeyCode::Esc | KeyCode::Char('I' | 'q') => {
                    app.dismiss_overlay();
                    return;
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    let reverse = code == KeyCode::BackTab;
                    let n = actions.len();
                    let index = app
                        .info_focus
                        .and_then(|a| actions.iter().position(|b| *b == a));
                    app.info_focus = Some(
                        actions[match (index, reverse) {
                            (Some(i), true) => (i + n - 1) % n,
                            (Some(i), false) => (i + 1) % n,
                            (None, true) => n - 1,
                            (None, false) => 0,
                        }],
                    );
                    return;
                }
                KeyCode::Char('m') => Some(ToggleMute),
                KeyCode::Char('p') => Some(TogglePin),
                KeyCode::Char('/') => Some(Search),
                KeyCode::Char('a') => Some(File),
                KeyCode::Enter | KeyCode::Char(' ') => app.info_focus,
                KeyCode::Up
                | KeyCode::Down
                | KeyCode::Char('j' | 'k')
                | KeyCode::PageUp
                | KeyCode::PageDown => {
                    handle_help_key(app, code);
                    return;
                }
                _ => None,
            };
            if let Some(action) = action {
                app.info_focus = Some(action);
                interaction::perform(app, worker, action);
            }
        }
        QuickSwitcher => {
            let entries = app.quick_entries();
            let page = app.modal_visible.max(1);
            match code {
                KeyCode::Esc => app.close_overlays(),
                KeyCode::Tab | KeyCode::BackTab => {
                    let sw = app.quick_switcher.as_mut().unwrap();
                    sw.global_messages = !sw.global_messages;
                    sw.selected = 0;
                    sw.scroll = 0;
                    app.reset_quick_search();
                    app.clear_global_search();
                }
                KeyCode::Up => {
                    if let Some(sw) = &mut app.quick_switcher {
                        sw.selected = sw.selected.saturating_sub(1);
                    }
                }
                KeyCode::Down | KeyCode::PageDown
                    if app.global_has_more()
                        && app
                            .quick_switcher
                            .as_ref()
                            .is_some_and(|s| s.selected + 1 >= entries.len()) =>
                {
                    app.more_global(worker);
                }
                KeyCode::Down => {
                    if let Some(sw) = &mut app.quick_switcher {
                        sw.selected = (sw.selected + 1).min(entries.len().saturating_sub(1));
                    }
                }
                KeyCode::PageUp => {
                    if let Some(sw) = &mut app.quick_switcher {
                        sw.selected = sw.selected.saturating_sub(page);
                    }
                }
                KeyCode::PageDown => {
                    if let Some(sw) = &mut app.quick_switcher {
                        sw.selected = (sw.selected + page).min(entries.len().saturating_sub(1));
                    }
                }
                KeyCode::Enter => {
                    let selected = app
                        .quick_switcher
                        .as_ref()
                        .map_or(0, |sw| sw.selected)
                        .min(entries.len().saturating_sub(1));
                    if let Some(&(chat_id, ..)) = entries.get(selected) {
                        if app.global_message_mode() {
                            if let Some((chat, message)) = app.global_hit_key(chat_id as usize) {
                                app.open_global_hit(worker, chat, message);
                            }
                        } else {
                            interaction::perform_target(
                                app,
                                worker,
                                ui::Target::QuickSwitchChat(chat_id),
                            );
                        }
                    }
                }
                key => {
                    if let Some(sw) = &mut app.quick_switcher {
                        let before = sw.query.clone();
                        if text::edit(&mut sw.query, &mut sw.cursor, key) && sw.query != before {
                            sw.query.truncate(text::cursor(&sw.query, 128));
                            sw.cursor = sw.cursor.min(sw.query.len());
                            sw.selected = 0;
                            sw.scroll = 0;
                        }
                    }
                }
            }
        }
        Folders => {
            let lists = app.store.chat_lists();
            let page = app.modal_visible.max(1);
            match code {
                KeyCode::Esc => app.close_overlays(),
                KeyCode::Up | KeyCode::Char('k') => {
                    app.folder_cursor = app.folder_cursor.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    app.folder_cursor = (app.folder_cursor + 1).min(lists.len().saturating_sub(1));
                }
                KeyCode::PageUp => {
                    app.folder_cursor = app.folder_cursor.saturating_sub(page);
                }
                KeyCode::PageDown => {
                    app.folder_cursor =
                        (app.folder_cursor + page).min(lists.len().saturating_sub(1));
                }
                KeyCode::Enter => {
                    interaction::perform_target(
                        app,
                        worker,
                        ui::Target::Folder(lists[app.folder_cursor.min(lists.len() - 1)].0),
                    );
                }
                _ => {}
            }
        }
        Help => {
            handle_help_key(app, code);
        }
        Settings => {
            handle_settings_key(app, worker, code);
        }
        ActionMenu => {
            let Some(index) = app.action_menu else { return };
            let count = menu::items(app).count();
            match code {
                KeyCode::Esc => app.close_overlays(),
                KeyCode::Up | KeyCode::Char('k') => app.action_menu = Some(index.saturating_sub(1)),
                KeyCode::Down | KeyCode::Char('j') => {
                    app.action_menu = Some((index + 1).min(count.saturating_sub(1)))
                }
                KeyCode::Enter => {
                    let action = menu::items(app).nth(index).map(|item| item.action);
                    if let Some(action) = action {
                        interaction::menu_action(app, worker, action);
                    }
                }
                KeyCode::Char(key) => {
                    let action = menu::items(app)
                        .find(|item| item.key == key)
                        .map(|item| item.action);
                    if let Some(action) = action {
                        interaction::menu_action(app, worker, action);
                    }
                }
                _ => {}
            }
        }
        InstantView => {
            let Some(reader) = &mut app.instant_view else {
                return;
            };
            let page = reader.page.saturating_sub(1).max(1) as isize;
            match code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    interaction::perform(app, worker, ui::Action::CloseInstantView);
                }
                KeyCode::Char('o') => {
                    interaction::perform(app, worker, ui::Action::OpenInstantViewBrowser);
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    reader.scroll_by(-1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    reader.scroll_by(1);
                }
                KeyCode::PageUp => {
                    reader.scroll_by(-page);
                }
                KeyCode::PageDown => {
                    reader.scroll_by(page);
                }
                KeyCode::Home => {
                    reader.set_scroll(0);
                }
                KeyCode::End => {
                    reader.set_scroll(usize::MAX);
                }
                _ => {}
            }
        }
        InlinePicker => {
            let Some(picker) = &app.inline_picker else {
                return;
            };
            let message = picker.message;
            let entry = app.active_messages().iter().find(|item| item.id == message);
            let count = entry.map_or(0, |item| item.inline_buttons().count());
            let selected = picker.selected.min(count.saturating_sub(1));
            match code {
                KeyCode::Esc => app.close_overlays(),
                KeyCode::Up | KeyCode::Char('k') => {
                    app.inline_picker.as_mut().unwrap().selected = selected.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    app.inline_picker.as_mut().unwrap().selected =
                        (selected + 1).min(count.saturating_sub(1));
                }
                KeyCode::Enter => {
                    if let Some((row, col, _)) =
                        entry.and_then(|item| item.inline_buttons().nth(selected))
                    {
                        interaction::perform_target(
                            app,
                            worker,
                            ui::Target::InlineButton(message, row, col),
                        );
                    } else {
                        app.close_overlays();
                    }
                }
                _ => {}
            }
        }
        LinkPicker => {
            let Some(picker) = &mut app.link_picker else {
                return;
            };
            let len = picker.items.len();
            match code {
                KeyCode::Esc => app.close_overlays(),
                KeyCode::Up | KeyCode::Char('k') => {
                    picker.selected = picker.selected.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') if len > 0 => {
                    picker.selected = (picker.selected + 1).min(len - 1);
                }
                KeyCode::Enter => {
                    let idx = picker.selected;
                    interaction::perform_target(app, worker, ui::Target::LinkEntry(idx));
                }
                _ => {}
            }
        }
        Topics => {
            let count = app
                .store
                .active_chat
                .and_then(|id| app.store.chat(id))
                .map_or(0, |chat| chat.topics.len());
            match code {
                KeyCode::Esc => app.close_overlays(),
                KeyCode::Up | KeyCode::Char('k') => {
                    app.topic_cursor = app.topic_cursor.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') if count > 0 => {
                    app.topic_cursor = (app.topic_cursor + 1).min(count - 1);
                }
                KeyCode::Enter => {
                    let idx = app.topic_cursor;
                    interaction::perform_target(app, worker, ui::Target::TopicEntry(idx));
                }
                _ => {}
            }
        }
        DeleteConfirm => {
            if matches!(code, KeyCode::Char('?' | 's')) {
                interaction::perform(
                    app,
                    worker,
                    if code == KeyCode::Char('?') {
                        ui::Action::Help
                    } else {
                        ui::Action::Settings
                    },
                );
            } else if !app.confirm_delete_many && app.delete_toggle && code == KeyCode::Tab {
                app.delete_revoke = !app.delete_revoke;
            } else if matches!(code, KeyCode::Char('y') | KeyCode::Enter) {
                interaction::perform(app, worker, ui::Action::Confirm);
            } else if matches!(code, KeyCode::Esc | KeyCode::Char('n')) {
                app.close_overlays();
            }
        }
        Forward => match code {
            KeyCode::Esc => app.close_overlays(),
            KeyCode::Up => app.move_selected(-1),
            KeyCode::Down => app.move_selected(1),
            KeyCode::Enter | KeyCode::F(5) | KeyCode::F(8) => {
                interaction::perform(
                    app,
                    worker,
                    match code {
                        KeyCode::F(5) => ui::Action::ForwardCopy,
                        KeyCode::F(8) => ui::Action::ForwardStrip,
                        _ => ui::Action::Confirm,
                    },
                );
            }
            key => {
                let before = app.core.forward.query.clone();
                if text::edit(
                    &mut app.core.forward.query,
                    &mut app.core.forward.cursor,
                    key,
                ) && app.core.forward.query != before
                {
                    app.core
                        .forward
                        .query
                        .truncate(text::cursor(&app.core.forward.query, 128));
                    app.forward.cursor = app.forward.cursor.min(app.forward.query.len());
                    app.selected_chat = app.filtered_chats().first().copied();
                    app.reveal_chat = true;
                }
            }
        },
        Attachments => {
            if code == KeyCode::F(10) {
                interaction::perform(app, worker, ui::Action::AttachmentSpoiler);
            } else if code == KeyCode::F(8)
                || (code == KeyCode::Enter
                    && app.attachments.as_ref().is_some_and(|p| p.quick_confirm))
            {
                interaction::perform(app, worker, ui::Action::Confirm);
            } else if code == KeyCode::Esc {
                app.close_overlays();
            } else if let Some(picker) = &mut app.attachments {
                picker.key(text::edit_key(code));
            }
        }
        Stickers => {
            stickers::key(app, worker, text::edit_key(code));
        }
        Preview => match code {
            KeyCode::Esc | KeyCode::Char('v') => app.close_preview(),
            KeyCode::Char(' ') => {
                app.media.animation.toggle(Instant::now());
            }
            KeyCode::Char('o') => app.open_selected_external(),
            KeyCode::Char('E') => {
                interaction::perform(app, worker, ui::Action::SaveFileAs);
            }
            KeyCode::Char('[') => {
                interaction::perform(app, worker, ui::Action::PreviewPrev);
            }
            KeyCode::Char(']') => {
                interaction::perform(app, worker, ui::Action::PreviewNext);
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                interaction::perform(app, worker, ui::Action::ZoomIn);
            }
            KeyCode::Char('-') => {
                interaction::perform(app, worker, ui::Action::ZoomOut);
            }
            KeyCode::Char('0') => {
                interaction::perform(app, worker, ui::Action::ZoomReset);
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down => {
                interaction::pan_key(app, code);
            }
            _ => {}
        },
    }
}

fn handle_ready_key(app: &mut App, worker: &TdWorker, code: KeyCode) -> bool {
    if code == KeyCode::Esc {
        app.quick_message.cancel_preparation();
        app.clipboard.cancel();
    }
    if code == KeyCode::Esc
        && let Some(check) = &mut app.message_check
    {
        check.cancel_pending();
    }
    app.notice = None;
    app.notice_error = false;
    app.media.last_error = None;
    app.auth.clear_message();
    if code == KeyCode::Esc && !app.has_overlay() && selection::active(app) {
        app.cancel_checked_copy();
        app.selection = None;
        return false;
    }
    if let Some(overlay) = app.active_overlay() {
        let takes_text = matches!(
            overlay,
            ActiveOverlay::QuickSwitcher | ActiveOverlay::Forward | ActiveOverlay::Attachments
        ) || (overlay == ActiveOverlay::Stickers
            && app.sticker_panel.search_focus)
            || (overlay == ActiveOverlay::Proxy && app.proxy.form.is_some());
        if code == KeyCode::Char('q') && !takes_text {
            app.dismiss_overlay();
        } else {
            handle_overlay_key(app, worker, code, overlay);
        }
        return false;
    }
    if app.completion_key_with_worker(worker, text::edit_key(code))
        || app.keyboard_key(worker, text::edit_key(code))
    {
        return false;
    }
    if !app.has_overlay()
        && matches!(code, KeyCode::Char('[') | KeyCode::Char(']'))
        && !(app.composer_focus && app.input_mode != InputMode::Off)
    {
        let lists = app.store.chat_lists();
        let index = lists
            .iter()
            .position(|(list, _)| *list == app.store.selected_list)
            .unwrap_or(0);
        let next = index
            .saturating_add_signed(if code == KeyCode::Char('[') { -1 } else { 1 })
            .min(lists.len() - 1);
        interaction::perform_target(app, worker, ui::Target::Folder(lists[next].0));
        return false;
    }
    if app.input_mode != InputMode::Off && app.composer_focus {
        if matches!(app.input_mode, InputMode::React(_))
            && matches!(code, KeyCode::PageUp | KeyCode::PageDown)
        {
            let pages = app.reaction_choices().len().div_ceil(8);
            app.parity.reaction_page = app
                .parity
                .reaction_page
                .saturating_add_signed(if code == KeyCode::PageUp { -1 } else { 1 })
                .min(pages.saturating_sub(1));
            return false;
        }
        if let InputMode::React(_) = app.input_mode
            && app.draft.is_empty()
            && let KeyCode::Char(c @ '1'..='8') = code
        {
            let index = usize::from(c as u8 - b'1');
            interaction::perform(app, worker, ui::Action::QuickReact(index));
            return false;
        }
        match code {
            KeyCode::Esc if app.input_mode == InputMode::Send => {
                app.input_mode = InputMode::Off;
                app.composer_focus = false;
            }
            KeyCode::Esc => interaction::finish_input(app),
            KeyCode::Tab => {
                app.composer_focus = false;
                app.focus_messages = true;
            }
            KeyCode::Enter => {
                submit_composer(app, worker);
            }
            KeyCode::Up => {
                app.selection = None;
                app.draft_cursor = text::move_vertical(
                    &app.draft,
                    app.draft_cursor,
                    app.composer_width.max(1),
                    -1,
                );
            }
            KeyCode::Down => {
                app.selection = None;
                app.draft_cursor =
                    text::move_vertical(&app.draft, app.draft_cursor, app.composer_width.max(1), 1);
            }
            key => {
                let removed =
                    if matches!(key, KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete) {
                        selection::remove_from_draft(app)
                    } else {
                        app.selection = None;
                        false
                    };
                if !(removed && matches!(key, KeyCode::Backspace | KeyCode::Delete)) {
                    text::edit(&mut app.core.draft, &mut app.core.draft_cursor, key);
                }
                app.observe_completion(Instant::now());
            }
        }
        return false;
    }
    match code {
        KeyCode::Char('q') => return true,
        KeyCode::Char('?' | 's') => {
            interaction::perform(
                app,
                worker,
                if code == KeyCode::Char('?') {
                    ui::Action::Help
                } else {
                    ui::Action::Settings
                },
            );
        }
        KeyCode::Char(c @ ('f' | 'c' | 'd' | 'a')) if !app.multi_select.is_empty() => {
            let action = match c {
                'f' => ui::Action::MultiForward,
                'c' => ui::Action::MultiCopy,
                'd' => ui::Action::MultiDelete,
                _ => {
                    for &id in &app.visible_messages {
                        if app.multi_select.len() < 100 && !app.multi_select.contains(&id) {
                            app.core.multi_select.push(id);
                        }
                    }
                    return false;
                }
            };
            interaction::perform(app, worker, action);
        }
        KeyCode::Char(' ') => {
            if !app.multi_select.is_empty() && app.focus_messages {
                if let Some(id) = app.selected_message {
                    app.toggle_multi_select_message(id);
                }
            } else {
                interaction::perform(
                    app,
                    worker,
                    if app.focus_messages
                        && app
                            .selected_message()
                            .is_some_and(store::Message::has_spoiler)
                    {
                        ui::Action::ToggleSpoiler
                    } else {
                        ui::Action::ChatMenu
                    },
                );
            }
        }
        KeyCode::Esc if !app.multi_select.is_empty() => {
            interaction::perform(app, worker, ui::Action::MultiClear);
        }
        KeyCode::Esc if app.show_chat_info => {
            app.show_chat_info = false;
        }
        KeyCode::Char('g') if app.show_search => app.more_search(worker),
        KeyCode::Esc if app.show_search => {
            app.clear_message_search();
            app.selected_message = app.store.messages.last().map(|message| message.id);
            app.timeline_anchor = None;
            app.sync_layout();
        }
        KeyCode::Esc if app.active_thread.is_some() => app.exit_discussion(worker),
        KeyCode::Esc if matches!(app.store.message_scope, Some(store::MessageScope::Forum(_))) => {
            app.exit_forum_topic(worker);
        }
        KeyCode::Esc => {
            if app.focus_messages {
                app.focus_messages = false;
            }
        }
        KeyCode::Tab => app.focus_messages = !app.focus_messages,
        KeyCode::Up | KeyCode::Char('k') => {
            if app.focus_messages {
                app.move_message(-1);
            } else {
                app.move_selected(-1);
            }
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if app.focus_messages {
                app.move_message(1);
                if !app.show_search
                    && (app.selected_message == app.store.messages.last().map(|msg| msg.id)
                        || app
                            .selected_album()
                            .is_some_and(|group| group.end == app.store.messages.len()))
                {
                    app.load_newer_near_bottom(worker);
                }
            } else {
                app.move_selected(1);
                if app.selected_chat == app.store.chat_ids().last() {
                    app.core
                        .load_chat_list(worker, app.core.store.selected_list);
                }
            }
        }
        KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l')
            if app.focus_messages && app.selected_album().is_some() =>
        {
            app.step_album(if matches!(code, KeyCode::Left | KeyCode::Char('h')) {
                -1
            } else {
                1
            });
        }
        KeyCode::Enter if !app.focus_messages => {
            if let Some(id) = app.selected_chat {
                app.select_chat(worker, id);
                app.sync_layout();
            }
        }
        KeyCode::Enter
            if app.focus_messages
                && app.multi_select.is_empty()
                && app.selected_message().is_some_and(|m| m.poll().is_some()) =>
        {
            interaction::perform(app, worker, ui::Action::Poll);
        }
        KeyCode::Enter if app.focus_messages && app.show_search && app.multi_select.is_empty() => {
            interaction::perform(app, worker, ui::Action::JumpToMessage);
        }
        KeyCode::Enter | KeyCode::Char('v') if app.focus_messages => {
            if app
                .selected_message()
                .is_some_and(|message| message.media.is_some())
            {
                interaction::perform(app, worker, ui::Action::Preview);
            } else if app.selected_message.is_some() {
                menu::open_message(app, worker);
            }
        }
        KeyCode::PageUp if app.focus_messages => {
            ui::scroll_timeline(app, -5);
        }
        KeyCode::PageDown if app.focus_messages => {
            ui::scroll_timeline(app, 5);
            app.load_newer_near_bottom(worker);
        }
        KeyCode::End if app.focus_messages => {
            interaction::perform(app, worker, ui::Action::Bottom);
        }
        KeyCode::Char(key) => {
            if let Some(action) = ui::action_for_key(key) {
                interaction::perform(app, worker, action);
            }
        }
        _ => {}
    }
    false
}

fn clipboard_shortcut(code: KeyCode, modifiers: KeyModifiers) -> bool {
    code == KeyCode::F(7)
        || (matches!(code, KeyCode::Char('v' | 'V'))
            && matches!(modifiers, KeyModifiers::CONTROL | KeyModifiers::SUPER))
}

fn handle_editor_shortcut(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> bool {
    use KeyCode::*;
    let op = match (modifiers, code) {
        (KeyModifiers::CONTROL, Char('w')) | (KeyModifiers::ALT, Backspace) => Backspace,
        (KeyModifiers::CONTROL, Char('u')) => Delete,
        (KeyModifiers::ALT, Left | Right) => code,
        (KeyModifiers::SHIFT | KeyModifiers::ALT, Enter) | (KeyModifiers::CONTROL, Char('j')) => {
            Enter
        }
        (KeyModifiers::CONTROL, Char('a')) => Char('a'),
        _ => return false,
    };
    let edit = |buf: &mut String, cursor: &mut usize, limit: usize| {
        match op {
            Backspace => return text::delete_prev_word(buf, cursor),
            Left => *cursor = text::prev_word(buf, *cursor),
            Right => *cursor = text::next_word(buf, *cursor),
            Delete => {
                buf.clear();
                *cursor = 0;
                return true;
            }
            Enter if limit != 0 => {
                text::insert(buf, cursor, "\n", limit);
                return true;
            }
            _ => {}
        }
        false
    };
    match app.active_overlay() {
        Some(ActiveOverlay::Proxy) => {
            if let Some((buf, cursor, _)) = app
                .proxy
                .form
                .as_mut()
                .and_then(|form| form.active_text_mut())
            {
                edit(buf, cursor, 0);
            }
        }
        Some(ActiveOverlay::QuickSwitcher) => {
            let sw = app.quick_switcher.as_mut().unwrap();
            if edit(&mut sw.query, &mut sw.cursor, 0) {
                sw.selected = 0;
                sw.scroll = 0;
            }
        }
        Some(ActiveOverlay::Forward) => {
            if edit(&mut app.core.forward.query, &mut app.core.forward.cursor, 0) {
                app.selected_chat = app.filtered_chats().first().copied();
                app.reveal_chat = true;
            }
        }
        Some(ActiveOverlay::Attachments) => {
            let picker = app.attachments.as_mut().unwrap();
            if picker.preparing.is_none() {
                match picker.focus {
                    attachments::Focus::Path => {
                        picker.quick_confirm = false;
                        edit(&mut picker.path, &mut picker.path_cursor, 0);
                    }
                    attachments::Focus::Caption => {
                        picker.quick_confirm = false;
                        edit(&mut picker.caption, &mut picker.caption_cursor, 4096);
                    }
                    attachments::Focus::Browser => {}
                }
            }
        }
        Some(ActiveOverlay::Stickers) if app.sticker_panel.search_focus => {
            edit(
                &mut app.core.sticker_panel.query,
                &mut app.core.sticker_panel.query_cursor,
                0,
            );
        }
        None if app.auth.setup.is_some() || app.auth.state != "authorizationStateReady" => {
            if op == Delete {
                app.auth.clear_input();
            } else if let Some((buf, cursor)) = app.auth.active_text_mut() {
                edit(buf, cursor, 0);
            }
        }
        None if app.composer_focus && app.input_mode != InputMode::Off => {
            if op == Char('a') {
                app.selection = Some(selection::Selection {
                    anchor: selection::Point {
                        source: selection::Source::Composer,
                        byte: 0,
                    },
                    head: selection::Point {
                        source: selection::Source::Composer,
                        byte: app.draft.len(),
                    },
                });
                return true;
            }
            if op == Enter
                && !matches!(
                    app.input_mode,
                    InputMode::Send | InputMode::Reply(_) | InputMode::Edit(_)
                )
            {
                return true;
            }
            if matches!(op, Backspace | Enter)
                && selection::remove_from_draft(app)
                && op == Backspace
            {
                return true;
            }
            app.selection = None;
            edit(&mut app.core.draft, &mut app.core.draft_cursor, 262144);
        }
        _ => {}
    }
    true
}

/// Shift+F12 inspects one rejected submission at a time, never a live send.
/// A destructive operation needs two independent presses against the same ID.
#[derive(Default)]
struct FailureReview {
    selected: Option<usize>,
    confirm: bool,
}

impl FailureReview {
    fn handle(&mut self, app: &mut App, worker: &TdWorker, key: event::KeyEvent) -> bool {
        if key.code != KeyCode::F(12)
            || app.has_overlay()
            || app.auth.state != "authorizationStateReady"
        {
            *self = Self::default();
            return false;
        }
        if key.kind != KeyEventKind::Press {
            return true;
        }
        if key.modifiers == KeyModifiers::SHIFT {
            let items: Vec<_> = app.failed_submissions().collect();
            self.confirm = false;
            if items.is_empty() {
                self.selected = None;
                app.notice = Some("没有待处理的失败记录".into());
            } else {
                let i = items
                    .iter()
                    .position(|e| Some(e.id) == self.selected)
                    .map_or(0, |i| (i + 1) % items.len());
                let item = &items[i];
                self.selected = Some(item.id);
                let action = if item.here { "恢复" } else { "前往" };
                app.notice = Some(format!(
                    "失败 {}/{} · {} · F12 {action} · Ctrl+Shift+F12 丢弃",
                    i + 1,
                    items.len(),
                    item.label
                ));
            }
            app.notice_error = false;
            return true;
        }
        let Some(id) = self.selected else {
            return false;
        };
        let Some(item) = app.failed_submissions().find(|e| e.id == id) else {
            *self = Self::default();
            return true;
        };
        if key.modifiers == KeyModifiers::ALT {
            *self = Self::default();
            if item.can_copy {
                interaction::perform(app, worker, ui::Action::CopyFailed(id));
            } else {
                app.notice = Some("这条失败记录没有可复制的自写文字".into());
                app.notice_error = true;
            }
            return true;
        }
        if key.modifiers == KeyModifiers::CONTROL | KeyModifiers::SHIFT {
            if !self.confirm {
                self.confirm = true;
                app.notice = Some("再次按 Ctrl+Shift+F12 丢弃该失败记录，其他按键取消".into());
                app.notice_error = true;
            } else {
                *self = Self::default();
                interaction::perform(app, worker, ui::Action::DiscardFailed(id));
            }
            return true;
        }
        *self = Self::default();
        if key.modifiers.is_empty() {
            interaction::perform(app, worker, ui::Action::ReviewFailed(id));
            return true;
        }
        false
    }
}

fn plain(modifiers: KeyModifiers) -> bool {
    (modifiers - KeyModifiers::SHIFT).is_empty()
}

// Hold only a plausible path prefix. Replayed keys bypass detection, preserving
// their original modifiers, order, and normal shortcut handling.
#[derive(Default)]
struct PathBurst {
    keys: Vec<event::KeyEvent>,
    value: String,
    last: Option<Instant>,
    ready: VecDeque<Event>,
}
impl PathBurst {
    fn settle(&mut self, eligible: bool) -> bool {
        self.last = None;
        if eligible && self.keys.len() > 1 && attachments::pasted_files(&self.value).is_some() {
            self.ready
                .push_back(Event::Paste(std::mem::take(&mut self.value)));
            self.keys.clear();
            true
        } else {
            self.ready.extend(self.keys.drain(..).map(Event::Key));
            self.value.clear();
            false
        }
    }

    fn push(&mut self, event: Event, now: Instant, queued: bool, eligible: bool) {
        if let Event::Key(key) = event {
            if key.kind == KeyEventKind::Release {
                return;
            }
            if eligible && plain(key.modifiers) {
                if matches!(key.code, KeyCode::Enter | KeyCode::Char('\r' | '\n'))
                    && self.settle(true)
                {
                    return;
                }
                if let KeyCode::Char(c) = key.code
                    && !c.is_control()
                {
                    if self.last.is_some_and(|t| {
                        !queued && now.duration_since(t) > Duration::from_millis(15)
                    }) {
                        self.settle(true);
                    }
                    if self.value.len() + c.len_utf8() <= 65536
                        && (self.last.is_some() || matches!(c, '/' | '~' | '\'' | '"' | 'f'))
                    {
                        self.keys.push(key);
                        self.value.push(c);
                        self.last = Some(now);
                        return;
                    }
                }
            }
        }
        self.settle(eligible);
        self.ready.push_back(event);
    }

    fn deadline(&self) -> Option<Instant> {
        self.last.map(|t| t + Duration::from_millis(35))
    }

    fn poll_event(
        &mut self,
        stream: &mut event::EventStream,
        cx: &mut std::task::Context<'_>,
        eligible: bool,
    ) -> io::Result<Option<Event>> {
        use futures_core::Stream;
        use std::pin::Pin;
        use std::task::Poll;

        if let Some(event) = self.ready.pop_front() {
            return Ok(Some(event));
        }
        let mut drained = false;
        for _ in 0..64 {
            match Pin::new(&mut *stream).poll_next(cx) {
                Poll::Ready(Some(Ok(ev))) => {
                    self.push(ev, Instant::now(), drained, eligible);
                    drained = true;
                    if !self.ready.is_empty() || self.last.is_none() {
                        break;
                    }
                }
                Poll::Ready(Some(Err(err))) => return Err(err),
                Poll::Ready(None) | Poll::Pending => break,
            }
        }
        if !drained
            && self
                .last
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(35))
        {
            self.settle(eligible);
        }
        Ok(self.ready.pop_front())
    }
}

fn next_deadline(
    app: &App,
    dirty: bool,
    last_draw: Option<Instant>,
    burst_deadline: Option<Instant>,
) -> Option<Instant> {
    let frame_deadline = if dirty || interaction::needs_tick(app) {
        Some(last_draw.map_or_else(Instant::now, |t| t + Duration::from_millis(33)))
    } else {
        None
    };
    [
        frame_deadline,
        burst_deadline,
        app.next_sync_deadline(!dirty),
        app.presence_deadline,
        app.media.animation_deadline(),
        app.media.idle_deadline(),
    ]
    .into_iter()
    .flatten()
    .min()
}

#[test]
fn burst_preserves_slash_and_converts_dropped_file_with_enter() {
    let mut burst = PathBurst::default();
    let key = |c| Event::Key(event::KeyEvent::from(KeyCode::Char(c)));
    let now = Instant::now();
    burst.push(key('/'), now, false, true);
    assert!(burst.ready.is_empty());
    burst.settle(true);
    assert_eq!(burst.ready.pop_front(), Some(key('/')));
    let path = std::env::current_dir().unwrap().join("Cargo.toml");
    let value = format!("\"{}\"", path.display());
    for c in value.chars() {
        burst.push(key(c), now, true, true);
    }
    burst.push(
        Event::Key(event::KeyEvent::from(KeyCode::Enter)),
        now,
        false,
        true,
    );
    assert_eq!(burst.ready.pop_front(), Some(Event::Paste(value)));
    assert!(burst.ready.is_empty());
}

fn run(demo: bool) -> io::Result<()> {
    let waker = Arc::new(TuiWaker::new());
    let transport = Arc::new(Mutex::new(notifications::State::with_waker(waker.clone())));
    let host = Arc::new(TuiHost {
        notifications: transport.clone(),
        waker: waker.clone(),
    });
    let (mut core, _session, mut worker) =
        CoreState::start_session(demo, host).map_err(io::Error::other)?;
    let hide_body = core.notifications.hide_body;
    core.notifications = transport.lock().unwrap().policy();
    core.notifications.hide_body = hide_body;
    let mut terminal = TerminalGuard::new()?;
    let mut app = App::from_session(core, MediaManager::with_waker(waker.clone()), transport);
    if !demo {
        app.mouse_enabled = config::Preferences::load().mouse_enabled.unwrap_or(true);
    }
    // Re-assert mouse capture after startup graphics queries (detect_picker)
    // finish so ConPTY / host terminals keep mouse tracking active.
    if app.mouse_enabled {
        let _ = enable_mouse_capture(terminal.terminal.backend_mut());
    }
    // Start EventStream only after startup stdio graphics queries complete.
    let mut event_stream = event::EventStream::new();
    let std_waker = std::task::Waker::from(waker.clone());
    let mut cx = std::task::Context::from_waker(&std_waker);
    let mut dirty = true;
    let mut capture = true;
    let mut last_draw = None::<Instant>;
    let mut burst = PathBurst::default();

    let mut failure_review = FailureReview::default();
    'running: loop {
        waker.clear();
        if dirty {
            app.observe_draft(Instant::now());
        }
        dirty |= !app.core.service(&worker, Instant::now(), true).is_empty();
        app.sync_layout();
        app.media.prune_idle(Instant::now());
        dirty |= app
            .media
            .poll_with_missing(|id, path| app.core.recover_missing_image(&worker, id, path));
        dirty |= app.media.poll_animations(Instant::now());
        let error = app.notifications_transport.lock().unwrap().poll_error();
        if let Some(error) = error {
            app.notifications.enabled = false;
            app.notice = Some(error);
            app.notice_error = true;
            if app.auth.state == "authorizationStateReady" && !app.demo {
                for request in app.notifications.requests() {
                    send_request(&mut app, &worker, request);
                }
            }
            dirty = true;
        }
        if app.core.restart_if_needed(&mut worker, Instant::now()) {
            let transport = Arc::new(Mutex::new(notifications::State::with_waker(waker.clone())));
            let hide_body = app.core.notifications.hide_body;
            app.core.host = Arc::new(TuiHost {
                notifications: transport.clone(),
                waker: waker.clone(),
            });
            app.core.notifications = transport.lock().unwrap().policy();
            app.core.notifications.hide_body = hide_body;
            let picker = app.media.picker_clone();
            app = App::from_session(
                app.core,
                MediaManager::from_picker_with_waker(picker, Some(waker.clone())),
                transport,
            );
            app.mouse_enabled = capture;
            dirty = true;
        }
        if capture != app.mouse_enabled {
            if app.mouse_enabled {
                enable_mouse_capture(terminal.terminal.backend_mut())?;
            } else {
                disable_mouse_capture(terminal.terminal.backend_mut())?;
            }
            capture = app.mouse_enabled;
            app.mouse_press = None;
            app.drag = None;
        }
        if last_draw.is_none_or(|t| t.elapsed() >= Duration::from_millis(33)) {
            dirty |= interaction::tick(&mut app);
        }
        if dirty && last_draw.is_none_or(|t| t.elapsed() >= Duration::from_millis(33)) {
            app.observe_draft(Instant::now());
            render(&mut terminal.terminal, &mut app)?;
            dirty = interaction::refresh_drag(&mut app);
            last_draw = Some(Instant::now());
        }

        app.sync_notification_view();
        {
            let mut transport = app.notifications_transport.lock().unwrap();
            transport.flush(&mut app.core.notifications);
            transport.write_pending(terminal.terminal.backend_mut())?;
        }
        if !dirty {
            dirty |= app.report_viewport(&worker, Instant::now());
        }
        let mut stream_pending = false;
        for _ in 0..64 {
            let Some(event) = burst.poll_event(&mut event_stream, &mut cx, accepts_drop(&app))?
            else {
                stream_pending = true;
                break;
            };
            match event {
                Event::Key(key)
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    if failure_review.handle(&mut app, &worker, key) {
                        dirty = true;
                        last_draw = None;
                        break;
                    }
                    let bare = plain(key.modifiers);
                    let modifiers = key.modifiers - KeyModifiers::SHIFT;
                    if !bare
                        && !matches!(
                            modifiers,
                            KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER
                        )
                    {
                        continue;
                    }
                    let discard_backup = key.code == KeyCode::F(12)
                        && key.modifiers == KeyModifiers::CONTROL
                        && key.kind == KeyEventKind::Press;
                    if !bare && !discard_backup && matches!(key.code, KeyCode::F(_) | KeyCode::Esc)
                    {
                        continue;
                    }
                    if key.code == KeyCode::Esc {
                        app.clipboard.cancel();
                    }
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        if app.auth.setup.is_none()
                            && app.auth.state == "authorizationStateReady"
                            && selection::active(&app)
                        {
                            interaction::perform(&mut app, &worker, ui::Action::Copy);
                        } else {
                            app.notice = Some("按 Ctrl+Q 退出".into());
                            app.notice_error = false;
                        }
                        dirty = true;
                        last_draw = None;
                        break;
                    }
                    if key.code == KeyCode::Char('q')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        break 'running;
                    }
                    if matches!(key.code, KeyCode::F(2 | 3))
                        && app.auth.setup.is_none()
                        && app.auth.state == "authorizationStateReady"
                        && app.active_overlay() != Some(ActiveOverlay::Settings)
                    {
                        continue;
                    }
                    if key.code == KeyCode::F(12)
                        && app.auth.state == "authorizationStateReady"
                        && !app.has_overlay()
                    {
                        let action = if discard_backup {
                            ui::Action::DiscardRecovery
                        } else {
                            ui::Action::RecoverDraft
                        };
                        interaction::perform(&mut app, &worker, action);
                    } else if key.code == KeyCode::F(2) {
                        let url = if app.auth.setup.is_some() || app.show_settings {
                            "https://my.telegram.org/apps"
                        } else {
                            app.auth
                                .confirmation_link
                                .as_deref()
                                .unwrap_or("https://my.telegram.org/apps")
                        };
                        if let Err(error) = open_url(url) {
                            app.notice = Some(error);
                        }
                    } else if key.code == KeyCode::F(6) {
                        interaction::perform(&mut app, &worker, ui::Action::ToggleMouse);
                    } else if key.code == KeyCode::F(3) && app.demo {
                        app.notice = Some("离线演示无需 API 配置".into());
                    } else if key.code == KeyCode::F(3) {
                        app.close_overlays();
                        app.auth.begin_setup();
                        app.show_settings = false;
                        app.show_help = false;
                    } else if key.code == KeyCode::F(9) {
                        if app.proxy.open {
                            app.dismiss_overlay();
                        } else {
                            app.open_proxy_modal(&worker);
                        }
                    } else if key.code == KeyCode::F(4) {
                        let was_open = app.show_settings;
                        app.close_overlays();
                        app.show_settings = !was_open;
                    } else if key.code == KeyCode::F(1) {
                        let was_open = app.show_help;
                        app.close_overlays();
                        app.show_help = !was_open;
                    } else if key.code == KeyCode::Char('s')
                        && modifiers == KeyModifiers::ALT
                        && !app.has_overlay()
                        && app.auth.state == "authorizationStateReady"
                    {
                        interaction::perform(&mut app, &worker, ui::Action::Silent);
                    } else if handle_editor_shortcut(&mut app, key.code, key.modifiers) {
                        // The focused field consumed this event.
                    } else if app.has_overlay() {
                        if app.active_overlay() == Some(ActiveOverlay::Attachments)
                            && modifiers == KeyModifiers::CONTROL
                            && key.code == KeyCode::Enter
                        {
                            interaction::perform(&mut app, &worker, ui::Action::Confirm);
                        } else if app.active_overlay() == Some(ActiveOverlay::Attachments)
                            && clipboard_shortcut(key.code, modifiers)
                        {
                            start_clipboard_paste(&mut app);
                        } else if bare {
                            handle_ready_key(&mut app, &worker, key.code);
                        }
                    } else if clipboard_shortcut(key.code, modifiers) {
                        start_clipboard_paste(&mut app);
                    } else if app.auth.setup.is_none()
                        && app.auth.state == "authorizationStateReady"
                    {
                        if modifiers == KeyModifiers::CONTROL {
                            let action = match key.code {
                                KeyCode::Char('b') => ui::Action::ToggleSidebar,
                                KeyCode::Char('k') => ui::Action::QuickSwitch,
                                KeyCode::Char('o') => ui::Action::File,
                                KeyCode::Char('f')
                                    if (app.composer_focus
                                        && app.input_mode == InputMode::Search)
                                        || app.show_search =>
                                {
                                    if !(app.composer_focus && app.input_mode == InputMode::Search)
                                    {
                                        interaction::perform(&mut app, &worker, ui::Action::Search);
                                    }
                                    ui::Action::CycleMediaFilter
                                }
                                _ => continue,
                            };
                            interaction::perform(&mut app, &worker, action);
                        } else if bare && handle_ready_key(&mut app, &worker, key.code) {
                            break 'running;
                        }
                    } else if bare {
                        if key.code == KeyCode::Esc {
                            if !app.auth.back() {
                                break 'running;
                            }
                        } else if key.code == KeyCode::Char('q') && !app.auth.has_input() {
                            break 'running;
                        } else if key.code == KeyCode::Char('s') && !app.auth.has_input() {
                            interaction::perform(&mut app, &worker, ui::Action::Settings);
                        } else {
                            let request = app.auth.key(text::edit_key(key.code));
                            app.send_auth_request(&worker, request);
                        }
                    }
                    dirty = true;
                }
                event @ (Event::FocusGained | Event::FocusLost) => {
                    dirty |= app.set_terminal_focus(matches!(event, Event::FocusGained));
                }
                Event::Paste(text) => {
                    paste_text(&mut app, &text);
                    dirty = true;
                }
                Event::Resize(_, _) => {
                    app.mouse_press = None;
                    app.drag = None;
                    app.last_click = None;
                    app.scrollbars.clear();
                    app.hit_targets.clear();
                    dirty = true;
                }
                Event::Mouse(mouse) => {
                    let changed = interaction::mouse(&mut app, &worker, mouse);
                    dirty |= changed;
                    if changed && matches!(mouse.kind, crossterm::event::MouseEventKind::Up(_)) {
                        last_draw = None;
                        break;
                    }
                }
                _ => {}
            }
        }
        if stream_pending {
            let deadline = next_deadline(&app, dirty, last_draw, burst.deadline());
            waker.wait(deadline);
        }
    }

    drop(event_stream);
    app.finish_session(&worker, Instant::now());
    worker.shutdown();
    Ok(())
}

fn open_url(url: &str) -> Result<(), String> {
    let valid_scheme = ["tg://", "mailto:", "tel:"].iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
            && url.len() > scheme.len()
            && !url.contains(|c: char| c.is_control() || c.is_whitespace())
    });
    if !(text::web_url(url) || valid_scheme) {
        return Err("链接地址无效".into());
    }
    launch_external(url).map_err(|error| format!("无法打开浏览器：{error}"))
}
fn launch_external(target: impl AsRef<std::ffi::OsStr>) -> io::Result<()> {
    let launcher = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    let child = Command::new(launcher)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .arg(target)
        .spawn()?;
    #[cfg(unix)]
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    #[cfg(not(unix))]
    drop(child);
    Ok(())
}

fn main() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous(info);
    }));
    if let Ok(dir) = config::Config::data_dir() {
        teleaf_core::diagnostics::install_crash_hook(dir, env!("CARGO_PKG_VERSION"));
    }
    let demo = match cli::parse(std::env::args().skip(1)) {
        Ok(cli::Command::DismissNotification) => return,
        Ok(cli::Command::TestNotification) => {
            match notifications::test_notification() {
                Ok(channel) => println!("Teleaf 通知通道 · {channel}"),
                Err(error) => {
                    eprintln!("Teleaf: {error}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Ok(cli::Command::Help) => {
            println!("{}", cli::HELP);
            return;
        }
        Ok(cli::Command::Version) => {
            println!("Teleaf TUI {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Ok(cli::Command::Check) => {
            match tdlib::runtime_info() {
                Ok((version, path)) => println!(
                    "Teleaf TUI {}\nTDLib {version}\n{}",
                    env!("CARGO_PKG_VERSION"),
                    path.display()
                ),
                Err(error) => {
                    eprintln!("Teleaf TUI: {error}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Ok(cli::Command::Run { demo }) => demo,
        Err(error) => {
            eprintln!("Teleaf: {error}");
            std::process::exit(2);
        }
    };
    if let Err(error) = run(demo) {
        eprintln!("Teleaf: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod interaction_tests {

    #[test]
    fn failed_outbox_terminal_review_never_discards_on_repeat_or_stale_choice() {
        let mut app = ui::tests::fixture();
        app.demo = false;
        let (worker, rx) = TdWorker::test_pair();
        app.input_mode = InputMode::Send;
        app.draft = "keep this".into();
        assert!(submit_composer(&mut app, &worker));
        let TdCommand::Request(sent) = rx.try_recv().unwrap() else {
            panic!()
        };
        app.draft = "newer".into();
        app.apply(TdEvent::Update(
            json!({"@type":"error","@extra": sent["@extra"]}),
        ));
        let mut review = FailureReview::default();
        let show = event::KeyEvent::new(KeyCode::F(12), KeyModifiers::SHIFT);
        let discard =
            event::KeyEvent::new(KeyCode::F(12), KeyModifiers::SHIFT | KeyModifiers::CONTROL);
        assert!(review.handle(&mut app, &worker, show));
        assert!(review.handle(&mut app, &worker, discard));
        assert!(review.handle(
            &mut app,
            &worker,
            event::KeyEvent {
                kind: KeyEventKind::Repeat,
                ..discard
            }
        ));
        assert!(app.has_failed_submissions());
        assert!(review.handle(&mut app, &worker, discard));
        assert!(!app.has_failed_submissions());
        assert_eq!(app.draft, "newer");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn stage5b_export_and_settings_reset_use_configured_directory() {
        let mut app = ui::tests::fixture();
        let (worker, _rx) = TdWorker::test_pair();
        let directory =
            std::env::temp_dir().join(format!("teleaf-custom-test-{}", std::process::id()));
        let downloads = directory.join("custom");
        let source = directory.join("media.jpg");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(&source, b"media").unwrap();
        app.demo = false;
        app.preference_dir = Some(directory.clone());
        app.download_dir = Some(downloads.to_string_lossy().into_owned());
        app.store.messages[1].media = Some(store::MediaRef {
            file_id: 50,
            kind: store::MediaKind::Photo,
            path: Some(source.to_string_lossy().into_owned()),
            detail: None,
        });
        for permission in [None, Some(false)] {
            app.store.messages[1].info.extras_mut().can_save = permission;
            app.save_selected_file();
            assert!(app.notice_error && !downloads.join("media.jpg").exists());
        }
        app.store.messages[1].info.extras_mut().can_save = Some(true);
        app.save_selected_file();
        assert_eq!(
            std::fs::read(downloads.join("media.jpg")).unwrap(),
            b"media"
        );
        app.show_settings = true;
        app.settings_focus = Some(ui::Action::ResetDownloads);
        handle_settings_key(&mut app, &worker, KeyCode::Enter);
        assert!(app.download_dir.is_none());
        let saved: Value =
            serde_json::from_slice(&std::fs::read(directory.join("config.json")).unwrap()).unwrap();
        assert_eq!(saved["download_dir"], "");
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn stage5b_partial_quote_keeps_unicode_and_clears_after_send() {
        use selection::{Point, Selection, Source};
        let mut app = ui::tests::fixture();
        let (worker, rx) = TdWorker::test_pair();
        app.store.messages[1].text = format!("a{}z", "中".repeat(300));
        let point = |byte| Point {
            source: Source::Message(2),
            byte,
        };
        app.selection = Some(Selection {
            anchor: point(901),
            head: point(1),
        });
        handle_ready_key(&mut app, &worker, KeyCode::Char('r'));
        assert_eq!(app.reply_quote.as_deref().unwrap().chars().count(), 256);
        app.draft = "ok".into();
        assert!(submit_composer(&mut app, &worker));
        let TdCommand::Request(r) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(
            r["reply_to"]["quote"],
            json!({"@type":"inputTextQuote","text":{"@type":"formattedText","text":"中".repeat(256),"entities":[]},"position":0})
        );
        assert!(app.reply_quote.is_none());
    }
    #[test]
    fn stage5b_attachment_keys_do_not_conflict() {
        let mut app = ui::tests::fixture();
        let (worker, _) = TdWorker::test_pair();
        interaction::open_attachments(&mut app, true);
        handle_ready_key(&mut app, &worker, KeyCode::F(10));
        assert!(app.attachments.as_ref().unwrap().spoiler);
        handle_ready_key(&mut app, &worker, KeyCode::F(5));
        assert!(!app.core.attachments.unwrap().photos);
    }

    #[test]
    fn sending_and_replying_keep_composer_focused_for_the_next_message() {
        for reply in [false, true] {
            let mut app = super::ui::tests::fixture();
            let (worker, requests) = super::TdWorker::test_pair();
            app.input_mode = if reply {
                super::InputMode::Reply(2)
            } else {
                super::InputMode::Send
            };
            app.composer_focus = true;
            app.draft = "第一条".into();
            super::handle_ready_key(&mut app, &worker, super::KeyCode::Enter);
            assert!(app.draft.is_empty());
            assert!(app.input_mode == super::InputMode::Send);
            assert!(app.composer_focus);
            assert!(app.focus_messages);
            assert!(requests.try_recv().is_ok());
            assert!(!super::handle_ready_key(
                &mut app,
                &worker,
                super::KeyCode::Char('q')
            ));
            assert_eq!(app.draft, "q");
            super::interaction::perform(&mut app, &worker, super::ui::Action::Submit);
            let super::tdlib::TdCommand::Request(request) = requests.try_recv().unwrap() else {
                panic!()
            };
            assert_eq!(request["input_message_content"]["text"]["text"], "q");
            assert!(request["reply_to"].is_null());
            assert!(app.composer_focus);
            super::handle_ready_key(&mut app, &worker, super::KeyCode::Esc);
            assert!(app.input_mode == super::InputMode::Off);
        }
    }

    #[test]
    fn editor_shortcuts_only_change_the_focused_field() {
        use super::*;
        let mut app = ui::tests::fixture();
        let (worker, _requests) = TdWorker::test_pair();
        interaction::perform(&mut app, &worker, ui::Action::Write);
        let newlines = [
            (KeyCode::Enter, KeyModifiers::SHIFT),
            (KeyCode::Enter, KeyModifiers::ALT),
            (KeyCode::Char('j'), KeyModifiers::CONTROL),
        ];
        for (code, mods) in newlines {
            assert!(handle_editor_shortcut(&mut app, code, mods));
        }
        assert_eq!(app.draft, "\n\n\n");
        app.composer_focus = false;
        handle_editor_shortcut(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        handle_editor_shortcut(&mut app, KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(app.draft, "\n\n\n");
        app.composer_focus = true;
        app.show_chat_info = true;
        handle_editor_shortcut(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        handle_editor_shortcut(&mut app, KeyCode::Enter, KeyModifiers::SHIFT);
        assert_eq!(app.draft, "\n\n\n");
        interaction::open_attachments(&mut app, false);
        app.attachments.as_mut().unwrap().focus = attachments::Focus::Caption;
        for (code, mods) in newlines {
            handle_editor_shortcut(&mut app, code, mods);
        }
        assert_eq!(app.attachments.as_ref().unwrap().caption, "\n\n\n");
        let words = |app: &mut App| {
            handle_editor_shortcut(app, KeyCode::Left, KeyModifiers::ALT);
            handle_editor_shortcut(app, KeyCode::Right, KeyModifiers::ALT);
            handle_editor_shortcut(app, KeyCode::Backspace, KeyModifiers::ALT);
            handle_editor_shortcut(app, KeyCode::Char('w'), KeyModifiers::CONTROL);
        };
        let p = app.attachments.as_mut().unwrap();
        p.focus = attachments::Focus::Path;
        p.path = "one two three".into();
        p.path_cursor = usize::MAX;
        words(&mut app);
        assert_eq!(app.attachments.as_ref().unwrap().path, "one ");
        interaction::perform(&mut app, &worker, ui::Action::QuickSwitch);
        paste_text(&mut app, "one two three");
        words(&mut app);
        assert_eq!(app.quick_switcher.as_ref().unwrap().query, "one ");
        app.close_overlays();
        app.sticker_picker = true;
        app.sticker_panel.search_focus = true;
        paste_text(&mut app, "one two three");
        words(&mut app);
        assert_eq!(app.sticker_panel.query, "one ");
        app.close_overlays();
        app.proxy.open = true;
        app.start_add_proxy(false);
        let form = app.proxy.form.as_mut().unwrap();
        form.field = 1;
        form.server = "one two three".into();
        form.server_cursor = usize::MAX;
        words(&mut app);
        assert_eq!(app.proxy.form.as_ref().unwrap().server, "one ");
        app.close_overlays();
        app.auth.begin_setup();
        let (buf, cursor) = app.auth.active_text_mut().unwrap();
        *buf = "one two three".into();
        *cursor = usize::MAX;
        words(&mut app);
        assert_eq!(app.auth.active_text_mut().unwrap().0, "one ");
        assert_eq!(app.draft, "\n\n\n");
    }

    #[test]
    fn settings_keyboard_works_when_mouse_is_disabled_before_and_after_login() {
        use super::*;
        for ready in [false, true] {
            let mut app = ui::tests::fixture();
            let (worker, _) = TdWorker::test_pair();
            if !ready {
                app.auth.state = "authorizationStateWaitPhoneNumber".into();
                app.auth.begin_setup();
            }
            interaction::perform(&mut app, &worker, ui::Action::Settings);
            interaction::perform(&mut app, &worker, ui::Action::ToggleMouse);
            assert!(!app.mouse_enabled);
            handle_settings_key(&mut app, &worker, KeyCode::Tab);
            if notifications::supported() {
                assert_eq!(app.settings_focus, Some(ui::Action::ToggleNotifications));
                handle_settings_key(&mut app, &worker, KeyCode::Tab);
            }
            if ready {
                assert_eq!(app.settings_focus, Some(ui::Action::Logout));
                handle_settings_key(&mut app, &worker, KeyCode::Tab);
            }
            assert_eq!(app.settings_focus, Some(ui::Action::ApiSetup));
            handle_settings_key(&mut app, &worker, KeyCode::BackTab);
            if ready {
                assert_eq!(app.settings_focus, Some(ui::Action::Logout));
                handle_settings_key(&mut app, &worker, KeyCode::BackTab);
            }
            if notifications::supported() {
                assert_eq!(app.settings_focus, Some(ui::Action::ToggleNotifications));
                handle_settings_key(&mut app, &worker, KeyCode::BackTab);
            }
            assert_eq!(app.settings_focus, Some(ui::Action::ToggleMouse));
            handle_settings_key(&mut app, &worker, KeyCode::Enter);
            assert!(app.mouse_enabled);
            handle_settings_key(&mut app, &worker, KeyCode::Char(' '));
            assert!(!app.mouse_enabled);
            handle_settings_key(&mut app, &worker, KeyCode::Esc);
            assert!(!app.show_settings);
            assert_eq!(app.settings_focus, None);
            if ready {
                handle_ready_key(&mut app, &worker, KeyCode::Char('i'));
                handle_ready_key(&mut app, &worker, KeyCode::Char('好'));
                assert_eq!(app.draft, "好");
            } else {
                app.auth.key(text::EditKey::Char('1'));
                assert_eq!(app.auth.setup.as_ref().unwrap().api_id, "1");
            }
        }
    }
    use super::*;
    use tdlib::TdCommand;

    #[test]
    fn bottom_keyboard_loads_more_chats_and_coalesces_until_response() {
        let mut app = ui::tests::fixture();
        app.focus_messages = false;
        app.selected_chat = Some(2);
        let (worker, commands) = TdWorker::test_pair();
        handle_ready_key(&mut app, &worker, KeyCode::Down);
        assert_eq!(app.selected_chat, Some(3));
        let TdCommand::Request(request) = commands.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request["@type"], "loadChats");
        handle_ready_key(&mut app, &worker, KeyCode::Down);
        assert!(commands.try_recv().is_err());
        app.apply(TdEvent::Update(
            json!({"@type":"error","code":404,"@extra":request["@extra"]}),
        ));
        handle_ready_key(&mut app, &worker, KeyCode::Down);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn edits_without_markup_invalidate_timeline_height() {
        let mut app = ui::tests::fixture();
        app.timeline_heights.insert(2, 12);
        app.apply(TdEvent::Update(
            json!({"@type":"updateMessageEdited","chat_id":1,"message_id":2}),
        ));
        assert!(!app.timeline_heights.contains_key(&2));
    }

    #[test]
    fn animation_pause_close_and_focus_loss_release_the_frame_pool() {
        let file = crate::animation::gif_fixture();
        let mut app = ui::tests::fixture();
        let (worker, _) = TdWorker::test_pair();
        for close in [true, false] {
            app.preview_message = Some(2);
            app.media
                .animation
                .request(40, file.path.to_str().unwrap(), (24, 12));
            let timeout = Instant::now() + Duration::from_secs(3);
            while !app.media.animation.poll(Instant::now()) {
                assert!(Instant::now() < timeout);
                std::thread::sleep(Duration::from_millis(5));
            }
            let next = app.media.animation.deadline().unwrap();
            assert!(app.media.animation.poll(next));
            assert_eq!(app.media.animation.frame_index(), Some(1));
            handle_ready_key(&mut app, &worker, KeyCode::Char(' '));
            assert!(app.media.animation.deadline().is_none());
            assert!(!app.media.animation.poll(next + Duration::from_secs(1)));
            if close {
                app.close_preview();
            } else {
                assert!(app.set_terminal_focus(false));
            }
            assert!(app.media.animation.image().is_none());
            assert!(app.media.animation.deadline().is_none());
        }
    }

    #[test]
    fn inline_timeline_animation_stops_offscreen_and_tray_animates_selected_only() {
        use ratatui::{Terminal, backend::TestBackend};

        let gif = crate::animation::gif_fixture();
        let gif_path = gif.path.to_str().unwrap().to_owned();
        let mut app = ui::tests::fixture();
        app.store.messages[1].media = Some(store::MediaRef {
            file_id: 0,
            path: None,
            kind: store::MediaKind::Animation,
            detail: Some(store::MediaFile {
                file_id: 77,
                path: Some(gif_path.clone()),
                size: 1024,
                builtin_animation: true,
            }),
        });
        let mut terminal = Terminal::new(TestBackend::new(110, 32)).unwrap();
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        assert_eq!(app.media.inline_animations.active_count(), 1);
        let timeout = Instant::now() + Duration::from_secs(3);
        while app.media.animation_deadline().is_none() {
            assert!(Instant::now() < timeout);
            app.media.poll_animations(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
        // Opening sticker tray stops inline timeline animations and only animates the selected GIF.
        app.sticker_picker = true;
        app.sticker_panel.tab = stickers::Tab::Gifs;
        app.store.saved_animations = vec![
            store::Sticker {
                file_id: 81,
                emoji: "[GIF]".into(),
                width: 24,
                height: 12,
                duration: 1,
                is_animation: true,
                preview: store::MediaRef {
                    file_id: 0,
                    path: None,
                    kind: store::MediaKind::Animation,
                    detail: Some(store::MediaFile {
                        file_id: 81,
                        path: Some(gif_path),
                        size: 1024,
                        builtin_animation: true,
                    }),
                },
            },
            store::Sticker {
                file_id: 82,
                emoji: "😊".into(),
                width: 128,
                height: 128,
                duration: 0,
                is_animation: false,
                preview: store::MediaRef {
                    file_id: 82,
                    path: None,
                    kind: store::MediaKind::Sticker,
                    detail: None,
                },
            },
        ];
        app.sticker_cursor = 0;
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        assert_eq!(app.media.inline_animations.active_count(), 0);
        assert!(app.media.animation.is_requested());
        // Moving cursor to a static item immediately stops the tray animation.
        app.sticker_cursor = 1;
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        assert!(!app.media.animation.is_requested());
        assert!(app.media.animation_deadline().is_none());
    }

    #[test]
    fn clipboard_image_requires_confirmation_preserves_reply_and_cleans_up() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.input_mode = InputMode::Reply(2);
        app.draft = "保留草稿".into();
        let image = clipboard::test_image();
        let path = image.path.clone();
        accept_clipboard(
            &mut app,
            1,
            InputMode::Reply(2),
            Ok(clipboard::Content::Image(image)),
        );
        assert!(requests.try_recv().is_err(), "paste must not send");
        assert!(path.exists());
        assert_eq!(app.attachments.as_ref().unwrap().reply_to, Some(2));
        assert_eq!(app.draft, "保留草稿");
        interaction::perform(&mut app, &worker, ui::Action::Cancel);
        assert!(!path.exists(), "cancel removes staged pixels");
        let image = clipboard::test_image();
        let path = image.path.clone();
        accept_clipboard(
            &mut app,
            1,
            InputMode::Reply(2),
            Ok(clipboard::Content::Image(image)),
        );
        assert!(app.attachments.as_ref().unwrap().quick_confirm);
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        let deadline = Instant::now() + Duration::from_secs(3);
        while !interaction::poll_attachments(&mut app, &worker) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!("send request")
        };
        assert_eq!(request["reply_to"]["message_id"], 2);
        assert_eq!(
            request["input_message_content"]["@type"],
            "inputMessagePhoto"
        );
        assert!(app.attachments.is_none());
        assert_eq!(app.draft, "保留草稿");
        assert!(!path.exists(), "PNG source is released after JPEG encoding");
        let jpeg = std::path::PathBuf::from(
            request["input_message_content"]["photo"]["path"]
                .as_str()
                .unwrap(),
        );
        assert!(
            jpeg.exists(),
            "TDLib can read the prepared JPEG after submission"
        );
        app.apply(TdEvent::Update(json!({
            "@type":"message","@extra":request["@extra"],"id":7,"chat_id":1,
            "sending_state":{"@type":"messageSendingStatePending"}
        })));
        assert!(jpeg.exists());
        app.apply(TdEvent::Update(json!({
            "@type":"updateMessageSendSucceeded","old_message_id":7,"message":{"id":8,"chat_id":1}
        })));
        assert!(!jpeg.exists());
    }

    #[test]
    fn menu_reply_and_delete_confirmation_preserve_requests() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        assert_eq!(app.action_menu, Some(0));
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        assert!(app.input_mode == InputMode::Reply(2));
        app.draft = "回复内容".into();
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        let TdCommand::Request(request) = requests.try_recv().expect("reply request") else {
            panic!("not a request")
        };
        assert_eq!(request["reply_to"]["message_id"], 2);
        assert_eq!(request["input_message_content"]["text"]["text"], "回复内容");
        handle_ready_key(&mut app, &worker, KeyCode::Esc);
        handle_ready_key(&mut app, &worker, KeyCode::Char('d'));
        handle_ready_key(&mut app, &worker, KeyCode::Esc);
        assert!(requests.try_recv().is_err());
        handle_ready_key(&mut app, &worker, KeyCode::Char('d'));
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        let TdCommand::Request(request) = requests.try_recv().expect("delete request") else {
            panic!("not a request")
        };
        assert_eq!(request["@type"], "deleteMessages");
    }

    #[test]
    fn opening_chat_focuses_messages_and_escape_returns_to_chats() {
        let mut app = ui::tests::fixture();
        let (worker, _requests) = TdWorker::test_pair();
        app.focus_messages = false;
        app.selected_chat = Some(2);
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        assert!(app.focus_messages);
        assert_eq!(app.store.active_chat, Some(2));
        assert!(!handle_ready_key(&mut app, &worker, KeyCode::Esc));
        assert!(!app.focus_messages);
    }
    #[test]
    fn ordinary_terminal_path_input_opens_review_and_only_clears_after_submission() {
        let path = std::env::temp_dir().join(format!("tg-input-path-{}.txt", std::process::id()));
        std::fs::write(&path, b"local attachment").unwrap();
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.input_mode = InputMode::Reply(2);
        app.draft = path.to_string_lossy().into_owned();
        assert!(submit_composer(&mut app, &worker));
        assert!(app.attachments.is_some());
        assert!(requests.try_recv().is_err());
        interaction::perform(&mut app, &worker, ui::Action::Cancel);
        assert_eq!(app.draft, path.to_string_lossy());
        submit_composer(&mut app, &worker);
        interaction::perform(&mut app, &worker, ui::Action::Confirm);
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(
            request["input_message_content"]["@type"],
            "inputMessageDocument"
        );
        assert_eq!(request["reply_to"]["message_id"], 2);
        assert!(app.draft.is_empty());
        assert!(app.attachments.is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn text_overlays_accept_q_and_chat_info_tabs_through_all_actions() {
        let mut app = ui::tests::fixture();
        let (worker, _requests) = TdWorker::test_pair();
        // QuickSwitcher must type 'q' instead of dismissing the overlay.
        app.quick_switcher = Some(QuickSwitcher::default());
        handle_ready_key(&mut app, &worker, KeyCode::Char('q'));
        assert_eq!(
            app.quick_switcher.as_ref().map(|sw| sw.query.as_str()),
            Some("q")
        );
        // Cursor Left/Right in QuickSwitcher must not reset selection.
        app.quick_switcher.as_mut().unwrap().selected = 1;
        handle_ready_key(&mut app, &worker, KeyCode::Left);
        assert_eq!(app.quick_switcher.as_ref().unwrap().selected, 1);
        app.close_overlays();

        // Forward dialog must type 'q' and handle Ctrl+W word delete.
        app.forward_message = Some(2);
        handle_ready_key(&mut app, &worker, KeyCode::Char('q'));
        assert_eq!(app.forward.query, "q");
        assert!(handle_editor_shortcut(
            &mut app,
            KeyCode::Char('w'),
            KeyModifiers::CONTROL
        ));
        assert!(app.forward.query.is_empty());
        app.close_overlays();

        // ChatInfo Tab must reach every action beyond index 3.
        app.show_chat_info = true;
        app.chat_info_modal = true;
        let mut visited = Vec::new();
        for _ in 0..10 {
            handle_ready_key(&mut app, &worker, KeyCode::Tab);
            visited.push(app.info_focus.unwrap());
        }
        assert!(visited.contains(&ui::Action::Archive));
        assert!(visited.contains(&ui::Action::MarkUnread));
        app.close_overlays();

        // Cancelling album delete via Esc must clear forward.album and multi_select.
        app.forward.album = true;
        app.multi_select = vec![1, 2];
        app.confirm_delete = Some(1);
        app.confirm_delete_many = true;
        handle_ready_key(&mut app, &worker, KeyCode::Esc);
        assert!(!app.forward.album);
        assert!(app.multi_select.is_empty());
        assert!(app.confirm_delete.is_none());
        assert!(!app.confirm_delete_many);
    }

    #[test]
    fn draw_line_expands_tabs_without_forced_width_and_selection_masks_spoilers() {
        let mut app = ui::tests::fixture();
        // Unrevealed spoiler text must be masked in selection copy.
        app.store.messages[0].text = "hi secret!".into();
        app.store.messages[0].info.extras_mut().entities = vec![store::TextEntity {
            start: 3,
            end: 9,
            kind: store::EntityKind::Spoiler,
        }];
        let id = app.store.messages[0].id;
        app.selection = Some(selection::Selection {
            anchor: selection::Point {
                source: selection::Source::Message(id),
                byte: 0,
            },
            head: selection::Point {
                source: selection::Source::Message(id),
                byte: 10,
            },
        });
        assert_eq!(
            selection::selected_text(&app).unwrap().as_deref(),
            Some("hi ░░░░░░!")
        );
        app.revealed_spoilers.insert(id);
        assert_eq!(
            selection::selected_text(&app).unwrap().as_deref(),
            Some("hi secret!")
        );

        // open_url rejects empty/whitespace mailto: and tel: URIs.
        assert!(open_url("mailto:").is_err());
        assert!(open_url("tel:").is_err());
        assert!(open_url("mailto:a b@c.com").is_err());

        // Sidebar toggle button [◁] must be clickable above Target::Panel(Pane::Timeline).
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        let toggle_rect =
            interaction::target_rect(&app, ui::Target::Command(ui::Action::ToggleSidebar))
                .expect("sidebar toggle button");
        let top_hit = app
            .hit_targets
            .iter()
            .rev()
            .find(|(r, _)| r.contains((toggle_rect.x, toggle_rect.y).into()))
            .map(|(_, t)| *t);
        assert_eq!(
            top_hit,
            Some(ui::Target::Command(ui::Action::ToggleSidebar))
        );
    }

    #[test]
    fn tui_waker_wakes_without_polling_and_idle_app_has_no_deadline() {
        use teleaf_core::WakeHandle;
        let waker = Arc::new(TuiWaker::new());
        // Pre-wait notification must not be lost.
        waker.wake();
        let start = Instant::now();
        waker.wait(None);
        assert!(start.elapsed() < Duration::from_millis(50));

        // Background std::task::Waker notification wakes an indefinite wait.
        let std_waker = std::task::Waker::from(waker.clone());
        let bg = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            std_waker.wake();
        });
        let start = Instant::now();
        waker.wait(None);
        bg.join().unwrap();
        assert!(start.elapsed() < Duration::from_millis(200));

        // Idle app with no pending timers has no deadline (sleeps indefinitely).
        let app = ui::tests::fixture();
        assert!(next_deadline(&app, false, None, None).is_none());

        // Dirty app or burst deadline schedules the earliest exact deadline.
        let now = Instant::now();
        let burst = now + Duration::from_millis(35);
        assert_eq!(
            next_deadline(&app, false, Some(now), Some(burst)),
            Some(burst)
        );
        assert_eq!(
            next_deadline(&app, true, Some(now), Some(burst)),
            Some(now + Duration::from_millis(33))
        );
    }
}
