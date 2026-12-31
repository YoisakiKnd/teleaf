//! Shared actions and layered mouse routing. Motion alone never requests a redraw.

use crate::{App, InputMode, TdWorker, text, ui};
use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use ui::{Action, ActiveOverlay, Editor, Pane, Target};

use teleaf_core::{Command, interaction as core_actions};
fn dispatch(app: &mut App, worker: &TdWorker, cmd: Command) -> bool {
    let delta = app.core.dispatch(worker, cmd, std::time::Instant::now());
    app.sync_layout();
    !delta.is_empty()
}
#[cfg(test)]
pub use teleaf_core::interaction::{open_attachments, poll_attachments};
pub use teleaf_core::interaction::{open_message_url, zoomable};
fn begin_input(app: &mut App, mode: InputMode) {
    core_actions::begin_input(app, mode);
    app.sync_layout();
}
pub fn finish_input(app: &mut App) {
    core_actions::finish_input(app);
    app.sync_layout();
}
pub fn menu_action(app: &mut App, worker: &TdWorker, action: Action) -> bool {
    crate::menu::take_action(app, action) && perform(app, worker, action)
}
pub fn perform(app: &mut App, worker: &TdWorker, action: Action) -> bool {
    if app.show_settings
        && matches!(
            action,
            Action::ApiSetup
                | Action::OpenLink
                | Action::ToggleMouse
                | Action::ToggleNotifications
                | Action::CycleTheme
                | Action::CleanStorage
                | Action::ProxySettings
        )
    {
        app.settings_focus = Some(action);
    }
    if action == Action::ChatInfo {
        app.info_scroll = 0;
        app.info_focus = None;
        app.modal_scroll = 0;
    }
    if action == Action::Bottom {
        app.timeline_top = app.timeline_max;
    }
    if action == Action::ResetDownloads {
        app.settings_focus = Some(Action::Logout);
    }
    match action {
        Action::CycleTheme => {
            if let Some(theme) = crate::theme::cycle() {
                app.media.theme_changed();
                app.persist(crate::config::Preferences {
                    theme: Some(theme.into()),
                    ..Default::default()
                });
                app.notice = Some(format!(
                    "界面配色已切换为：{}",
                    crate::theme::palette().name
                ));
                app.notice_error = false;
            } else {
                app.notice = Some("当前终端不支持切换配色（NO_COLOR 或基础色模式）".into());
                app.notice_error = true;
            }
        }
        Action::ToggleMouse => {
            app.mouse_enabled = !app.mouse_enabled;
            app.persist(crate::config::Preferences {
                mouse_enabled: Some(app.mouse_enabled),
                ..Default::default()
            });
        }
        Action::Reply => {
            if let Some(id) = app.selected_message {
                let quote = crate::selection::ordered(app).and_then(|(a, b)| {
                    if a.source != crate::selection::Source::Message(id)
                        || a.source != b.source
                        || a == b
                    {
                        return None;
                    }
                    Some(
                        crate::selection::visible_slice(
                            app,
                            app.selected_message()?,
                            a.byte..b.byte,
                        )
                        .chars()
                        .take(256)
                        .collect(),
                    )
                });
                let result = dispatch(app, worker, Command::PerformAction(action));
                app.reply_quote = quote;
                return result;
            }
            return false;
        }
        Action::Copy => {
            let value = match crate::selection::selected_text(app) {
                Ok(Some(value)) => {
                    if crate::selection::ordered(app).is_some_and(|(p, _)| {
                        matches!(p.source, crate::selection::Source::Message(_))
                    }) {
                        let ids = app
                            .active_messages()
                            .iter()
                            .filter(|m| {
                                crate::selection::range(
                                    app,
                                    crate::selection::Source::Message(m.id),
                                )
                                .is_some()
                            })
                            .map(|m| m.id)
                            .collect();
                        app.start_checked_copy(worker, ids, value, false);
                        return true;
                    }
                    value
                }
                Ok(None) => return dispatch(app, worker, Command::PerformAction(action)),
                Err(error) => {
                    app.notice = Some(error);
                    return true;
                }
            };
            app.notice = Some(match copy(&value) {
                Ok(()) => {
                    if crate::terminal::prefer_terminal_clipboard() {
                        "已请求终端写入剪贴板".into()
                    } else {
                        "已复制文字".into()
                    }
                }
                Err(e) => format!("复制失败：{e}；可按 F6 使用终端选字"),
            });
        }
        _ => {
            return dispatch(app, worker, Command::PerformAction(action));
        }
    }
    true
}
pub(crate) fn copy(value: &str) -> Result<(), String> {
    if crate::terminal::prefer_terminal_clipboard() {
        return crate::terminal::terminal_clipboard(value);
    }
    #[cfg(windows)]
    {
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.set_text(value))
            .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        copy_command("pbcopy", &[], value.as_bytes().to_vec())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if crate::terminal::present("WSL_DISTRO_NAME") {
            let bytes = std::iter::once(0xfeff)
                .chain(value.encode_utf16())
                .flat_map(u16::to_le_bytes)
                .collect();
            return copy_command("clip.exe", &[], bytes);
        }
        for (name, args) in [
            ("wl-copy", &[][..]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ] {
            if copy_command(name, args, value.as_bytes().to_vec()).is_ok() {
                return Ok(());
            }
        }
        // X11 needs the owner alive after set_text. Limit a stalled backend to one worker.
        static OWNER: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let text = value.to_owned();
        std::thread::spawn(move || {
            let result = (|| {
                let mut owner = OWNER.try_lock().map_err(|_| "剪贴板忙".to_owned())?;
                if owner.is_none() {
                    *owner = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
                }
                owner
                    .as_mut()
                    .unwrap()
                    .set_text(text)
                    .map_err(|e| e.to_string())
            })();
            let _ = tx.send(result);
        });
        rx.recv_timeout(std::time::Duration::from_millis(600))
            .map_err(|_| "剪贴板超时".to_owned())?
    }
}

#[cfg(not(windows))]
fn copy_command(name: &str, args: &[&str], data: Vec<u8>) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut command = Command::new(name);
    if name == "pbcopy" {
        command.env("LC_CTYPE", "UTF-8");
    }
    let mut child = command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = tx.send(stdin.write_all(&data));
    });
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success()
                    && matches!(
                        rx.recv_timeout(deadline.saturating_duration_since(Instant::now())),
                        Ok(Ok(()))
                    )
                {
                    return Ok(());
                }
                return Err("系统剪贴板不可用".into());
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("系统剪贴板超时".into());
            }
        }
    }
}

#[derive(Clone, Copy)]
pub enum Drag {
    Text {
        anchor: crate::selection::Point,
        x: u16,
        y: u16,
        moved: bool,
    },
    Scroll {
        pane: Pane,
        area: ratatui::layout::Rect,
        maximum: usize,
        moved: bool,
    },
    Image {
        area: ratatui::layout::Rect,
        x: u16,
        y: u16,
        view: crate::media::View,
        moved: bool,
    },
    Cancelled,
}

fn point(target: Target) -> Option<crate::selection::Point> {
    match target {
        Target::Text(point) => Some(point),
        Target::Cursor(Editor::Composer, byte) => Some(crate::selection::Point {
            source: crate::selection::Source::Composer,
            byte,
        }),
        _ => None,
    }
}
fn resolve_row(app: &App, rect: ratatui::layout::Rect, target: Target, x: u16) -> Option<Target> {
    use ui::RowSource::*;
    use unicode_segmentation::UnicodeSegmentation;
    let Target::TextRow(hit) = target else {
        return Some(target);
    };
    let value: &str = match hit.source {
        Message(id) => crate::selection::value(app, crate::selection::Source::Message(id))?,
        Editor(ui::Editor::Composer) => &app.draft,
        Editor(ui::Editor::QuickSwitch) => &app.quick_switcher.as_ref()?.query,
        Editor(ui::Editor::StickerSearch) => &app.sticker_panel.query,
        Editor(ui::Editor::AttachmentPath) => &app.attachments.as_ref()?.path,
        Editor(ui::Editor::AttachmentCaption) => &app.attachments.as_ref()?.caption,
        Editor(ui::Editor::Auth(i)) => {
            if let Some(form) = &app.auth.setup {
                form.field(i)
            } else {
                app.auth.input_text()
            }
        }
        Editor(ui::Editor::Proxy(i)) => {
            let form = app.proxy.form.as_ref()?;
            match i {
                1 => &form.server,
                2 => &form.port,
                3 => &form.user_or_secret,
                4 => &form.password,
                _ => return None,
            }
        }
    };
    let col = usize::from(x.saturating_sub(rect.x));
    let mut used = 0;
    let mut byte = hit.cursor_end;
    for (offset, g) in value.get(hit.start..hit.end)?.grapheme_indices(true) {
        used += if hit.masked {
            1
        } else {
            text::grapheme_width(g)
        };
        if col < used {
            byte = hit.start + offset;
            break;
        }
    }
    Some(match hit.source {
        Message(id) => Target::Text(crate::selection::Point {
            source: crate::selection::Source::Message(id),
            byte,
        }),
        Editor(kind) => Target::Cursor(kind, byte),
    })
}

fn point_at(
    app: &App,
    x: u16,
    y: u16,
    source: crate::selection::Source,
) -> Option<crate::selection::Point> {
    use crate::selection::Source;
    let &(rect, target) = app
        .hit_targets
        .iter()
        .rev()
        .filter(|(r, t)| {
            r.width > 0
                && matches!(
                    (source, t),
                    (
                        Source::Composer,
                        Target::TextRow(ui::TextRowHit {
                            source: ui::RowSource::Editor(Editor::Composer),
                            ..
                        })
                    ) | (
                        Source::Message(_),
                        Target::TextRow(ui::TextRowHit {
                            source: ui::RowSource::Message(_),
                            ..
                        })
                    )
                )
        })
        .min_by_key(|(r, _)| {
            (
                y.abs_diff(r.y),
                x.abs_diff(x.clamp(r.x, r.right().saturating_sub(1).max(r.x))),
            )
        })?;
    point(resolve_row(app, rect, target, x)?)
}

#[cfg(test)]
pub(crate) fn target_rect(app: &App, wanted: Target) -> Option<ratatui::layout::Rect> {
    for &(rect, target) in app.hit_targets.iter().rev() {
        if matches!(target, Target::TextRow(_))
            && matches!(wanted, Target::Text(_) | Target::Cursor(..))
        {
            for x in rect.x..rect.right() {
                if resolve_row(app, rect, target, x) == Some(wanted) {
                    return Some(ratatui::layout::Rect::new(x, rect.y, 1, 1));
                }
            }
        } else if target == wanted {
            return Some(rect);
        }
    }
    None
}

fn drag_text(app: &mut App, anchor: crate::selection::Point, x: u16, y: u16) -> bool {
    let Some(head) = point_at(app, x, y, anchor.source) else {
        return false;
    };
    let selection = crate::selection::Selection { anchor, head };
    let changed = app.selection != Some(selection);
    app.selection = Some(selection);
    match head.source {
        crate::selection::Source::Composer => {
            app.composer_focus = true;
            app.focus_messages = true;
            app.draft_cursor = head.byte;
            if app.input_mode == InputMode::Off {
                app.input_mode = InputMode::Send;
            }
        }
        crate::selection::Source::Message(id) => {
            app.selected_message = Some(id);
            app.composer_focus = false;
            app.focus_messages = true;
        }
    }
    changed
}
pub fn needs_tick(app: &App) -> bool {
    matches!(
        app.drag,
        Some(Drag::Text {
            anchor: crate::selection::Point {
                source: crate::selection::Source::Message(_),
                ..
            },
            moved: true,
            ..
        })
    ) && !app.has_overlay()
}

pub fn tick(app: &mut App) -> bool {
    let Some(Drag::Text {
        anchor,
        y,
        moved: true,
        ..
    }) = app.drag
    else {
        return false;
    };
    if !matches!(anchor.source, crate::selection::Source::Message(_)) || app.has_overlay() {
        return false;
    }
    let Some((area, _)) = app
        .hit_targets
        .iter()
        .find(|(_, t)| *t == Target::Panel(Pane::Timeline))
    else {
        return false;
    };
    let delta = if y <= area.y {
        -1
    } else if y >= area.bottom().saturating_sub(1) {
        1
    } else {
        0
    };
    delta != 0 && ui::scroll_timeline(app, delta)
}
pub fn refresh_drag(app: &mut App) -> bool {
    if let Some(Drag::Text {
        anchor,
        x,
        y,
        moved: true,
    }) = app.drag
        && matches!(anchor.source, crate::selection::Source::Message(_))
        && !app.has_overlay()
    {
        return drag_text(app, anchor, x, y);
    }
    false
}
pub fn pan_key(app: &mut App, key: KeyCode) -> bool {
    let (dx, dy) = match key {
        KeyCode::Left => (-100, 0),
        KeyCode::Right => (100, 0),
        KeyCode::Up => (0, -100),
        KeyCode::Down => (0, 100),
        _ => return false,
    };
    app.preview_view.pan_by(dx, dy)
}
fn scroll_modal(app: &mut App, top: usize) -> bool {
    use ActiveOverlay::*;
    let Some(active) = app.active_overlay() else {
        return false;
    };
    let select = |cursor: &mut usize, len: usize| {
        let next = top.min(len.saturating_sub(1));
        let changed = *cursor != next;
        *cursor = next;
        changed
    };
    match active {
        InstantView => app.instant_view.as_mut().unwrap().set_scroll(top),
        Folders | QuickSwitcher => {
            let visible = app.modal_visible.max(1);
            let count = if active == Folders {
                app.store.chat_lists().len()
            } else {
                app.quick_entries().len()
            };
            let top = top.min(count.saturating_sub(visible));
            let last = (top + visible - 1).min(count.saturating_sub(1));
            if let Some(sw) = &mut app.quick_switcher {
                let before = (sw.scroll, sw.selected);
                sw.scroll = top;
                sw.selected = sw.selected.clamp(top, last);
                before != (sw.scroll, sw.selected)
            } else {
                let before = (app.modal_scroll, app.folder_cursor);
                app.modal_scroll = top as u16;
                app.folder_cursor = app.folder_cursor.clamp(top, last);
                before != (app.modal_scroll, app.folder_cursor)
            }
        }
        Help | Settings | ChatInfo => {
            let next = u16::try_from(top).unwrap_or(u16::MAX);
            let changed = app.modal_scroll != next;
            app.modal_scroll = next;
            changed
        }
        Attachments => {
            let picker = app.attachments.as_mut().unwrap();
            let max = picker.entries.len().saturating_sub(picker.visible);
            let next = top.min(max);
            let changed = picker.offset != next;
            picker.offset = next;
            picker.cursor = picker.cursor.max(picker.offset).min(
                (picker.offset + picker.visible.saturating_sub(1))
                    .min(picker.entries.len().saturating_sub(1)),
            );
            changed
        }
        ActionMenu => {
            let len = crate::menu::items(app).count();
            select(app.action_menu.as_mut().unwrap(), len)
        }
        Proxy if app.proxy.form.is_none() => {
            select(&mut app.core.proxy.selected, app.core.proxy.entries.len())
        }
        Topics => {
            let count = app
                .store
                .active_chat
                .and_then(|id| app.store.chat(id))
                .map_or(0, |chat| chat.topics.len());
            select(&mut app.topic_cursor, count)
        }
        LinkPicker => {
            let p = app.link_picker.as_mut().unwrap();
            select(&mut p.selected, p.items.len())
        }
        InlinePicker => {
            let message = app.inline_picker.as_ref().unwrap().message;
            let count = app
                .active_messages()
                .iter()
                .find(|m| m.id == message)
                .map_or(0, |m| m.inline_buttons().count());
            select(&mut app.inline_picker.as_mut().unwrap().selected, count)
        }
        _ => false,
    }
}

fn move_drag(app: &mut App, worker: &TdWorker, mouse: MouseEvent) -> bool {
    let Some(drag) = app.drag else {
        app.mouse_press = None;
        return false;
    };
    match drag {
        Drag::Text { anchor, .. } => {
            let changed = drag_text(app, anchor, mouse.column, mouse.row);
            app.drag = Some(Drag::Text {
                anchor,
                x: mouse.column,
                y: mouse.row,
                moved: true,
            });
            changed
        }
        Drag::Scroll {
            pane,
            area,
            maximum,
            ..
        } => {
            let maximum = if pane == Pane::Timeline {
                app.timeline_max
            } else {
                maximum
            };
            let row = mouse
                .row
                .saturating_sub(area.y)
                .min(area.height.saturating_sub(1));
            let top =
                usize::from(row) * maximum / usize::from(area.height.saturating_sub(1).max(1));
            app.drag = Some(Drag::Scroll {
                pane,
                area,
                maximum,
                moved: true,
            });
            activate(app, worker, Target::Scroll(pane, top))
        }
        Drag::Image {
            area, x, y, view, ..
        } => {
            app.drag = Some(Drag::Image {
                area,
                x,
                y,
                view,
                moved: true,
            });
            app.preview_view.pan_from(
                view,
                (
                    i32::from(mouse.column) - i32::from(x),
                    i32::from(mouse.row) - i32::from(y),
                ),
                (u32::from(area.width), u32::from(area.height)),
            )
        }
        Drag::Cancelled => false,
    }
}
fn click_action(app: &mut App, worker: &TdWorker, target: Target, mouse: MouseEvent) -> bool {
    let double = app.last_click.is_some_and(|(previous, x, y, time)| {
        let same = previous == target
            || point(previous)
                .zip(point(target))
                .is_some_and(|(a, b)| a.source == b.source);
        same && x.abs_diff(mouse.column) <= 1
            && y.abs_diff(mouse.row) <= 1
            && time.elapsed() <= std::time::Duration::from_millis(350)
    });
    app.last_click = Some((target, mouse.column, mouse.row, std::time::Instant::now()));
    if double && app.multi_select.is_empty() && !app.show_search {
        app.last_click = None;
        if let Some(point) = point(target) {
            activate(app, worker, target);
            if crate::selection::word(app, point) {
                return true;
            }
            app.selection = None;
            if let crate::selection::Source::Message(id) = point.source
                && app
                    .active_messages()
                    .iter()
                    .any(|m| m.id == id && m.media.is_some())
            {
                app.selected_message = Some(id);
                return perform(app, worker, Action::Preview);
            }
            return true;
        }
        if let Target::Message(id) = target
            && app
                .active_messages()
                .iter()
                .any(|m| m.id == id && m.media.is_some())
        {
            app.selected_message = Some(id);
            return perform(app, worker, Action::Preview);
        }
    }
    let cleared =
        if point(target).is_some() || matches!(target, Target::Message(_) | Target::Composer) {
            app.selection.take().is_some()
        } else {
            false
        };
    activate(app, worker, target) || cleared
}

pub fn mouse(app: &mut App, worker: &TdWorker, mouse: MouseEvent) -> bool {
    // A key or a TDLib update can change the modal before the next frame.
    if !app.mouse_enabled || app.hit_overlay != app.active_overlay() {
        return false;
    }
    match mouse.kind {
        MouseEventKind::Moved => return false,
        MouseEventKind::Drag(MouseButton::Left) => {
            return move_drag(app, worker, mouse);
        }
        MouseEventKind::Drag(_) => return false,
        _ => {}
    }
    let target = app
        .hit_targets
        .iter()
        .rev()
        .find(|(area, _)| area.contains((mouse.column, mouse.row).into()))
        .and_then(|(rect, target)| resolve_row(app, *rect, *target, mouse.column));
    match mouse.kind {
        MouseEventKind::Down(button @ (MouseButton::Left | MouseButton::Right)) => {
            app.mouse_press = target.map(|target| (button, target));
            app.drag = if button == MouseButton::Left {
                target.map(|target| {
                    if let Some(anchor) = point(target) {
                        Drag::Text {
                            anchor,
                            x: mouse.column,
                            y: mouse.row,
                            moved: false,
                        }
                    } else if let Target::Scroll(pane, _) = target {
                        app.scrollbars
                            .iter()
                            .find(|(p, _, _)| *p == pane)
                            .map(|(_, area, maximum)| Drag::Scroll {
                                pane,
                                area: *area,
                                maximum: *maximum,
                                moved: false,
                            })
                            .unwrap_or(Drag::Cancelled)
                    } else if let Target::Image(area) = target {
                        Drag::Image {
                            area,
                            x: mouse.column,
                            y: mouse.row,
                            view: app.preview_view,
                            moved: false,
                        }
                    } else {
                        Drag::Cancelled
                    }
                })
            } else {
                None
            };
            matches!(
                target,
                Some(
                    Target::Command(_)
                        | Target::Folder(_)
                        | Target::FolderPage(_)
                        | Target::MessageAction(_, _)
                        | Target::InlineButton(_, _, _)
                        | Target::Media(_)
                        | Target::Chat(_)
                )
            )
        }
        MouseEventKind::Up(MouseButton::Left) => {
            let pressed = app.mouse_press.take();
            let drag = app.drag.take();
            match drag {
                Some(Drag::Text {
                    anchor,
                    moved: true,
                    ..
                }) => {
                    drag_text(app, anchor, mouse.column, mouse.row);
                    return true;
                }
                Some(Drag::Scroll { moved: true, .. } | Drag::Image { moved: true, .. }) => {
                    return true;
                }
                _ => {}
            }
            let matches = pressed.zip(target).is_some_and(|((button, down), up)| {
                button == MouseButton::Left
                    && (down == up
                        || point(down)
                            .zip(point(up))
                            .is_some_and(|(a, b)| a.source == b.source))
            });
            if !matches {
                return pressed.is_some();
            }
            click_action(app, worker, target.expect("target"), mouse);
            true
        }
        MouseEventKind::Up(MouseButton::Right) => {
            if !app
                .mouse_press
                .take()
                .zip(target)
                .is_some_and(|((button, down), up)| {
                    button == MouseButton::Right
                        && (down == up
                            || point(down)
                                .zip(point(up))
                                .is_some_and(|(a, b)| a.source == b.source))
                })
            {
                return false;
            }
            let id = match target {
                Some(
                    Target::Message(id)
                    | Target::Media(id)
                    | Target::MessageAction(id, _)
                    | Target::Text(crate::selection::Point {
                        source: crate::selection::Source::Message(id),
                        ..
                    }),
                ) => Some(id),
                _ => None,
            };
            if let Some(id) = id {
                if crate::selection::range(app, crate::selection::Source::Message(id)).is_none() {
                    app.selection = None;
                }
                app.selected_message = Some(id);
                app.focus_messages = true;
                app.composer_focus = false;
                crate::menu::open_message(app, worker);
                true
            } else if matches!(
                target,
                Some(Target::Cursor(Editor::Composer, _) | Target::Composer)
            ) && crate::selection::active(app)
            {
                crate::menu::open(app, worker, crate::menu::Scope::Selection);
                true
            } else {
                false
            }
        }
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
            app.mouse_press = None;
            app.drag = None;
            let direction = if mouse.kind == MouseEventKind::ScrollUp {
                -1
            } else {
                1
            };
            let delta = direction * crate::terminal::scroll_lines();
            if let Some(overlay) = app.active_overlay() {
                use ActiveOverlay::*;
                if matches!(target, None | Some(Target::Backdrop)) {
                    return false;
                }
                let top = match overlay {
                    InstantView => return app.instant_view.as_mut().unwrap().scroll_by(delta),
                    Attachments => {
                        let p = app.attachments.as_mut().unwrap();
                        if matches!(
                            target,
                            Some(
                                Target::AttachmentQueue
                                    | Target::AttachmentRemove(_)
                                    | Target::Scroll(Pane::AttachmentQueue, _)
                            )
                        ) {
                            let top = p.queue_offset.saturating_add_signed(direction);
                            return activate(
                                app,
                                worker,
                                Target::Scroll(Pane::AttachmentQueue, top),
                            );
                        }
                        p.offset.saturating_add_signed(delta)
                    }
                    QuickSwitcher => {
                        let count = app.quick_entries().len();
                        let sw = app.quick_switcher.as_mut().unwrap();
                        let before = sw.selected;
                        sw.selected = before
                            .saturating_add_signed(direction)
                            .min(count.saturating_sub(1));
                        if direction > 0 && before == sw.selected {
                            return app.more_global(worker);
                        }
                        return before != sw.selected;
                    }
                    Preview => {
                        return matches!(target, Some(Target::Image(_)))
                            && zoomable(app)
                            && app.preview_view.step(if delta < 0 { 1 } else { -1 });
                    }
                    Stickers => {
                        let cols = app.sticker_panel.columns.max(1);
                        let rows = app.sticker_panel.rows.max(1);
                        let len = app.sticker_items().len();
                        let before = app.sticker_panel.top;
                        app.sticker_panel.top = before
                            .saturating_add_signed(direction)
                            .min(len.div_ceil(cols).saturating_sub(rows));
                        let start = app.sticker_panel.top * cols;
                        if app.sticker_cursor < start {
                            app.sticker_cursor =
                                (start + app.sticker_cursor % cols).min(len.saturating_sub(1));
                        }
                        if app.sticker_cursor >= start + rows * cols {
                            app.sticker_cursor =
                                (start + (rows - 1) * cols + app.sticker_cursor % cols)
                                    .min(len.saturating_sub(1));
                        }
                        return before != app.sticker_panel.top;
                    }
                    Forward => {
                        let before = app.selected_chat;
                        app.move_selected(direction);
                        return before != app.selected_chat;
                    }
                    Choice => {
                        app.choice_key(
                            worker,
                            if delta < 0 {
                                text::EditKey::Up
                            } else {
                                text::EditKey::Down
                            },
                        );
                        return true;
                    }
                    DeleteConfirm => return false,
                    Help | Settings | ChatInfo | Folders => {
                        usize::from(app.modal_scroll).saturating_add_signed(delta)
                    }
                    InlinePicker => app
                        .inline_picker
                        .as_ref()
                        .unwrap()
                        .selected
                        .saturating_add_signed(direction),
                    LinkPicker => app
                        .link_picker
                        .as_ref()
                        .unwrap()
                        .selected
                        .saturating_add_signed(direction),
                    ActionMenu => app.action_menu.unwrap().saturating_add_signed(direction),
                    Topics => app.topic_cursor.saturating_add_signed(direction),
                    Proxy => app.proxy.selected.saturating_add_signed(direction),
                    PollCreator | Contacts | FolderEditor | ScheduledMessages | StoryViewer => {
                        return false;
                    }
                };
                return scroll_modal(app, top);
            }
            match target {
                Some(Target::Panel(Pane::ChatInfo) | Target::Scroll(Pane::ChatInfo, _)) => {
                    let top = usize::from(app.info_scroll).saturating_add_signed(delta);
                    activate(app, worker, Target::Scroll(Pane::ChatInfo, top))
                }
                Some(Target::Panel(Pane::Folders) | Target::Folder(_) | Target::FolderPage(_))
                    if app.store.chat_lists().len() > 2 =>
                {
                    let before = app.folder_offset;
                    app.folder_offset = before
                        .saturating_add_signed(direction)
                        .min(app.store.chat_lists().len().saturating_sub(1));
                    before != app.folder_offset
                }
                Some(
                    Target::Panel(Pane::Timeline)
                    | Target::Message(_)
                    | Target::Media(_)
                    | Target::MessageAction(_, _)
                    | Target::Text(crate::selection::Point {
                        source: crate::selection::Source::Message(_),
                        ..
                    })
                    | Target::Scroll(Pane::Timeline, _)
                    | Target::ReferencedMessage(_)
                    | Target::Quote(_, _)
                    | Target::Reaction(_, _)
                    | Target::AlbumItem(_)
                    | Target::PreviewLink(_)
                    | Target::InstantViewLink(_)
                    | Target::InlineButton(_, _, _)
                    | Target::CommentThread(_)
                    | Target::PinnedBanner(_)
                    | Target::Command(
                        Action::Bottom
                        | Action::QuoteBack
                        | Action::ToggleSidebar
                        | Action::Topics
                        | Action::ExitTopic
                        | Action::Search
                        | Action::ChatInfo
                        | Action::ChatMenu
                        | Action::Back
                        | Action::PollOption(_, _),
                    ),
                ) => {
                    let changed = ui::scroll_timeline(app, delta);
                    if delta < 0
                        && app.timeline_top <= 3
                        && !app.show_search
                        && !app.store.history_exhausted
                        && !app.history_loading
                    {
                        perform(app, worker, Action::History);
                    }
                    changed | (delta > 0 && app.load_newer_near_bottom(worker))
                }
                Some(
                    Target::Panel(Pane::Chats)
                    | Target::Chat(_)
                    | Target::Folder(_)
                    | Target::Scroll(Pane::Chats, _),
                ) => {
                    let before = app.chat_offset;
                    app.chat_offset = app.chat_offset.saturating_add_signed(direction).min(
                        app.store
                            .chat_ids()
                            .count()
                            .saturating_sub(app.chat_visible),
                    );
                    let at_end = app.chat_offset
                        >= app
                            .store
                            .chat_ids()
                            .count()
                            .saturating_sub(app.chat_visible);
                    let loading = delta > 0
                        && at_end
                        && app
                            .core
                            .load_chat_list(worker, app.core.store.selected_list);
                    before != app.chat_offset || loading
                }
                _ => false,
            }
        }
        _ => false,
    }
}

pub fn perform_target(app: &mut App, worker: &TdWorker, target: Target) -> bool {
    activate(app, worker, target)
}

fn activate(app: &mut App, worker: &TdWorker, target: Target) -> bool {
    match target {
        Target::Folder(list) => {
            let changed = core_actions::select_folder(app, worker, list);
            app.sync_layout();
            changed
        }
        Target::FolderPage(delta) => {
            let before = app.folder_offset;
            app.folder_offset = before
                .saturating_add_signed(delta)
                .min(app.store.chat_lists().len().saturating_sub(1));
            before != app.folder_offset
        }
        Target::Media(id)
        | Target::MessageAction(id, Action::Preview)
        | Target::Reaction(id, _)
        | Target::Quote(id, _)
        | Target::InlineButton(id, _, _)
        | Target::CommentThread(id)
        | Target::PreviewLink(id)
        | Target::InstantViewLink(id)
        | Target::Command(Action::PollOption(id, _))
            if !app.multi_select.is_empty() =>
        {
            activate(app, worker, Target::Message(id))
        }
        Target::AlbumItem(id) => {
            if !app.active_messages().iter().any(|message| message.id == id) {
                return false;
            }
            app.selected_message = Some(id);
            app.focus_messages = true;
            app.composer_focus = false;
            app.selection = None;
            true
        }
        Target::PreviewLink(id) | Target::InstantViewLink(id) => {
            let link = app
                .core
                .active_messages()
                .iter()
                .find(|message| message.id == id)
                .and_then(|message| message.info.extras().link_preview.as_ref());
            match (target, link) {
                (Target::PreviewLink(_), Some(link)) => {
                    let url = link.url.clone();
                    open_message_url(app, worker, &url)
                }
                (Target::InstantViewLink(_), Some(link)) if link.has_instant_view() => {
                    let url = link.url.clone();
                    app.open_instant_view(worker, url)
                }
                _ => false,
            }
        }
        Target::Media(id) if app.show_search => app.jump_to(worker, id),
        Target::Media(id) | Target::MessageAction(id, Action::Preview) => {
            activate(app, worker, Target::Message(id));
            perform(app, worker, Action::Preview);
            true
        }
        Target::MessageAction(id, action) => {
            activate(app, worker, Target::Message(id));
            perform(app, worker, action)
        }
        Target::TextRow(_) => false,
        Target::Text(point) => match point.source {
            crate::selection::Source::Composer => {
                activate(app, worker, Target::Cursor(Editor::Composer, point.byte))
            }
            crate::selection::Source::Message(id) => {
                if app.multi_select.is_empty()
                    && app
                        .active_messages()
                        .iter()
                        .find(|m| m.id == id)
                        .is_some_and(|m| {
                            m.info.extras().entities.iter().any(|e| {
                                matches!(e.kind, crate::store::EntityKind::Spoiler)
                                    && (e.start..e.end).contains(&point.byte)
                            })
                        })
                {
                    app.selected_message = Some(id);
                    app.focus_messages = true;
                    app.composer_focus = false;
                    perform(app, worker, Action::ToggleSpoiler)
                } else {
                    activate(app, worker, Target::Message(id))
                }
            }
        },
        Target::Chat(id) => {
            if app.forward_message.is_some() {
                let changed = app.selected_chat != Some(id);
                app.selected_chat = Some(id);
                return changed;
            }
            let changed = app.input_mode != InputMode::Off
                || app.selected_chat != Some(id)
                || app.store.active_chat != Some(id)
                || !app.focus_messages;
            dispatch(app, worker, Command::SelectChat(id));
            changed
        }
        Target::ReferencedMessage(id) if !app.multi_select.is_empty() => {
            let mut owners = app
                .active_messages()
                .iter()
                .filter(|message| {
                    message.info.extras().reply.as_ref().is_some_and(|reply| {
                        Some(reply.chat_id) == app.store.active_chat && reply.message_id == id
                    })
                })
                .map(|message| message.id);
            let owner = owners.next().filter(|_| owners.next().is_none());
            owner.is_some_and(|id| activate(app, worker, Target::Message(id)))
        }
        Target::Quote(_, id) | Target::ReferencedMessage(id) => {
            core_actions::jump_reference(app, worker, id)
        }
        Target::Message(id) => {
            if !app.multi_select.is_empty() {
                app.selected_message = Some(id);
                app.focus_messages = true;
                app.toggle_multi_select_message(id);
                return true;
            }
            if app.show_search {
                return app.jump_to(worker, id);
            }
            let changed =
                app.selected_message != Some(id) || !app.focus_messages || app.composer_focus;
            app.selected_message = Some(id);
            app.focus_messages = true;
            app.composer_focus = false;
            changed
        }
        Target::GlobalSearchHit(chat, message) => app.open_global_hit(worker, chat, message),
        Target::QuickSwitchChat(0) => perform(app, worker, Action::Saved),
        Target::QuickSwitchChat(id) => dispatch(app, worker, Command::SelectChat(id)),
        Target::Cursor(Editor::QuickSwitch, position) => {
            if let Some(sw) = &mut app.quick_switcher {
                let next = text::cursor(&sw.query, position);
                let changed = sw.cursor != next;
                sw.cursor = next;
                changed
            } else {
                false
            }
        }
        Target::PinnedBanner(id) => {
            app.multi_select.is_empty() && activate(app, worker, Target::ReferencedMessage(id))
        }
        Target::Reaction(message_id, index) => app.toggle_reaction_at(worker, message_id, index),
        Target::Composer => {
            if app.sticker_picker {
                crate::stickers::close(app);
            }
            if app.store.active_chat.is_none() {
                return false;
            }
            let changed = !app.composer_focus || app.input_mode == InputMode::Off;
            if app.input_mode == InputMode::Off {
                app.input_mode = InputMode::Send;
            }
            app.focus_messages = true;
            app.composer_focus = true;
            changed
        }
        Target::Cursor(Editor::Composer, position) => {
            let changed = activate(app, worker, Target::Composer);
            let position = text::cursor(&app.draft, position);
            let moved = text::cursor(&app.draft, app.draft_cursor) != position;
            app.draft_cursor = position;
            changed || moved
        }
        Target::Cursor(Editor::Auth(index), position) => {
            if let Some(form) = &mut app.core.auth.setup {
                let changed =
                    form.focused != index || app.core.auth.setup_cursors[index] != position;
                form.focused = index;
                app.auth.setup_cursors[index] = position;
                changed
            } else {
                let changed = app.auth.cursor != position;
                app.auth.cursor = position;
                changed
            }
        }
        Target::ProxyEntry(index) => {
            if index < app.proxy.entries.len() {
                let same = app.proxy.selected == index;
                app.proxy.selected = index;
                if same {
                    app.toggle_selected_proxy(worker);
                }
                true
            } else {
                false
            }
        }
        Target::ProxyField(index) => {
            if let Some(form) = &mut app.proxy.form {
                form.field = index.min(form.field_count() - 1);
                true
            } else {
                false
            }
        }
        Target::Cursor(Editor::Proxy(field), position) => {
            if let Some(form) = &mut app.proxy.form {
                form.field = field.min(form.field_count() - 1);
                if let Some((buf, cursor, _)) = form.active_text_mut() {
                    *cursor = text::cursor(buf, position);
                }
                true
            } else {
                false
            }
        }
        Target::LinkEntry(index) => {
            let item = app
                .link_picker
                .as_ref()
                .and_then(|picker| picker.items.get(index))
                .cloned();
            app.link_picker = None;
            match item {
                Some(crate::store::LinkItem::Url(url)) => open_message_url(app, worker, &url),
                Some(crate::store::LinkItem::InstantView(url)) => {
                    app.open_instant_view(worker, url)
                }
                Some(crate::store::LinkItem::Tag(tag)) => {
                    begin_input(app, InputMode::Search);
                    app.parity.filter = crate::parity::MediaFilter::All;
                    app.draft = tag;
                    crate::submit_composer(app, worker)
                }
                Some(crate::store::LinkItem::Mention(handle)) => {
                    app.search_mention(worker, &handle);
                    true
                }
                None => false,
            }
        }
        Target::TopicEntry(index) => {
            let topic = app
                .store
                .active_chat
                .and_then(|chat| app.store.chat(chat)?.topics.get(index))
                .map(|topic| topic.thread_id);
            topic.is_some_and(|id| dispatch(app, worker, Command::SelectTopic(id)))
        }
        Target::InlineButton(id, row, col) => {
            core_actions::inline_button(app, worker, id, row, col)
        }
        Target::CommentThread(message_id) => app.open_discussion(worker, message_id),
        Target::Action(action) => menu_action(app, worker, action),
        Target::Sticker(index) => {
            app.sticker_panel.search_focus = false;
            app.sticker_cursor = index;
            perform(app, worker, Action::Confirm)
        }
        Target::StickerTab(tab) => crate::stickers::select_tab(app, worker, tab),
        Target::AttachmentEntry(index) => {
            if let Some(picker) = &mut app.attachments {
                picker.activate(index);
            }
            true
        }
        Target::AttachmentRemove(index) => {
            if let Some(picker) = &mut app.attachments
                && index < picker.selected.len()
            {
                picker.remove_selected(index);
            }
            true
        }
        Target::Cursor(Editor::AttachmentPath, position) => {
            if let Some(picker) = &mut app.attachments {
                picker.quick_confirm = false;
                picker.focus = crate::attachments::Focus::Path;
                picker.path_cursor = position;
            }
            true
        }
        Target::Cursor(Editor::AttachmentCaption, position) => {
            if let Some(picker) = &mut app.attachments {
                picker.quick_confirm = false;
                picker.focus = crate::attachments::Focus::Caption;
                picker.caption_cursor = position;
            }
            true
        }
        Target::Cursor(Editor::StickerSearch, position) => {
            app.sticker_panel.search_focus = true;
            app.sticker_panel.query_cursor = position;
            true
        }
        Target::Command(action) => perform(app, worker, action),
        Target::Scroll(Pane::Timeline, top) => {
            let forward = top > app.timeline_top;
            let changed = ui::set_timeline_top(app, top);
            if top == 0 && !app.show_search && !app.store.history_exhausted && !app.history_loading
            {
                perform(app, worker, Action::History);
            }
            changed | (forward && app.load_newer_near_bottom(worker))
        }
        Target::Scroll(Pane::Modal, top) => scroll_modal(app, top),
        Target::Scroll(Pane::ChatInfo, top) if !app.has_overlay() && app.show_chat_info => {
            let next = u16::try_from(top).unwrap_or(u16::MAX);
            let changed = app.info_scroll != next;
            app.info_scroll = next;
            changed
        }
        Target::Scroll(Pane::AttachmentQueue, top)
            if app.active_overlay() == Some(ActiveOverlay::Attachments) =>
        {
            let p = app.attachments.as_mut().unwrap();
            let before = p.queue_offset;
            p.queue_offset = top.min(p.selected.len().saturating_sub(p.queue_visible));
            before != p.queue_offset
        }
        Target::Scroll(Pane::Chats, top) => {
            let changed = top != app.chat_offset;
            app.chat_offset = top;
            if top + app.chat_visible >= app.store.chat_ids().count() {
                app.core
                    .load_chat_list(worker, app.core.store.selected_list);
            }
            changed
        }
        Target::Backdrop if app.has_overlay() => {
            app.dismiss_overlay();
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        handle_ready_key,
        store::Message,
        tdlib::{TdCommand, TdEvent},
    };
    use crossterm::event::KeyModifiers;
    use ratatui::{Terminal, backend::TestBackend, layout::Rect};
    use serde_json::json;

    fn draw(app: &mut App, width: u16, height: u16) {
        Terminal::new(TestBackend::new(width, height))
            .unwrap()
            .draw(|frame| ui::draw(frame, app))
            .unwrap();
    }
    fn event(app: &mut App, worker: &TdWorker, kind: MouseEventKind, area: Rect) -> bool {
        mouse(
            app,
            worker,
            MouseEvent {
                kind,
                column: area.x,
                row: area.y,
                modifiers: KeyModifiers::NONE,
            },
        )
    }
    fn target(app: &App, wanted: Target) -> Rect {
        target_rect(app, wanted).expect("visible target")
    }
    fn click(app: &mut App, worker: &TdWorker, wanted: Target) -> bool {
        let rect = target(app, wanted);
        event(app, worker, MouseEventKind::Down(MouseButton::Left), rect);
        event(app, worker, MouseEventKind::Up(MouseButton::Left), rect)
    }
    #[test]
    fn stale_mouse_targets_and_confirmation_shortcuts_do_not_leak() {
        let mut app = ui::tests::fixture();
        let (worker, _requests) = TdWorker::test_pair();
        draw(&mut app, 80, 24);
        app.confirm_delete = Some(2);
        assert!(!click(&mut app, &worker, Target::Command(Action::Search)));
        assert!(app.input_mode == InputMode::Off);
        handle_ready_key(&mut app, &worker, KeyCode::Char('?'));
        assert_eq!(app.active_overlay(), Some(ActiveOverlay::Help));
        assert!(app.confirm_delete.is_none());
    }

    #[test]
    fn proxy_pops_to_settings_and_every_backdrop_dismisses() {
        let mut app = ui::tests::fixture();
        let (worker, _requests) = TdWorker::test_pair();
        perform(&mut app, &worker, Action::Settings);
        let mut visited = vec![];
        for _ in 0..7 {
            handle_ready_key(&mut app, &worker, KeyCode::Tab);
            visited.push(app.settings_focus.unwrap());
        }
        for a in [
            Action::ApiSetup,
            Action::OpenLink,
            Action::CycleTheme,
            Action::ProxySettings,
            Action::CleanStorage,
            Action::ToggleMouse,
        ] {
            assert!(visited.contains(&a));
        }
        if crate::notifications::supported() {
            assert!(visited.contains(&Action::ToggleNotifications));
        }
        for escape in [true, false] {
            handle_ready_key(&mut app, &worker, KeyCode::Char('p'));
            draw(&mut app, 80, 24);
            assert_eq!(app.active_overlay(), Some(ActiveOverlay::Proxy));
            if escape {
                handle_ready_key(&mut app, &worker, KeyCode::Esc);
            } else {
                assert!(click(&mut app, &worker, Target::Backdrop));
            }
            assert_eq!(app.active_overlay(), Some(ActiveOverlay::Settings));
        }
        app.close_overlays();
        for overlay in [
            ActiveOverlay::Topics,
            ActiveOverlay::Forward,
            ActiveOverlay::DeleteConfirm,
            ActiveOverlay::Proxy,
        ] {
            match overlay {
                ActiveOverlay::Topics => app.show_topics = true,
                ActiveOverlay::Forward => app.forward_message = Some(2),
                ActiveOverlay::DeleteConfirm => app.confirm_delete = Some(2),
                _ => app.proxy.open = true,
            }
            draw(&mut app, 80, 24);
            assert_eq!(app.active_overlay(), Some(overlay));
            assert!(click(&mut app, &worker, Target::Backdrop));
            assert!(!app.has_overlay());
        }
    }

    #[test]
    fn chat_info_owns_keys_and_docked_scroll_is_independent() {
        let mut app = ui::tests::fixture();
        let (worker, _requests) = TdWorker::test_pair();
        app.show_chat_info = true;
        draw(&mut app, 80, 12);
        for key in [
            KeyCode::Char('j'),
            KeyCode::PageDown,
            KeyCode::Char('f'),
            KeyCode::Char('d'),
            KeyCode::Tab,
        ] {
            assert!(!handle_ready_key(&mut app, &worker, key));
        }
        assert!(app.modal_scroll > 1);
        assert_eq!(app.info_focus, Some(Action::ToggleMute));
        assert_eq!(app.selected_message, Some(2));
        assert!(app.forward_message.is_none() && app.confirm_delete.is_none());
        assert!(!handle_ready_key(&mut app, &worker, KeyCode::Char('q')));
        assert!(!app.has_overlay());
        app.show_chat_info = true;
        draw(&mut app, 120, 12);
        let panel = target(&app, Target::Panel(Pane::ChatInfo));
        assert!(event(&mut app, &worker, MouseEventKind::ScrollDown, panel));
        let scroll = app.info_scroll;
        assert!(scroll > 0);
        perform(&mut app, &worker, Action::ChatMenu);
        draw(&mut app, 120, 12);
        assert!(scroll_modal(&mut app, 2));
        assert_eq!(app.action_menu, Some(2));
        assert_eq!(app.info_scroll, scroll);
        open_attachments(&mut app, false);
        let p = app.attachments.as_mut().unwrap();
        p.visible = 1;
        p.entries.resize(
            4,
            crate::attachments::Entry {
                path: Default::default(),
                identity: Default::default(),
                directory: false,
                bytes: Some(1),
            },
        );
        assert!(scroll_modal(&mut app, 2));
        assert_eq!(app.attachments.as_ref().unwrap().offset, 2);
        assert_eq!(app.info_scroll, scroll);
    }

    #[test]
    fn transient_input_never_becomes_a_chat_draft() {
        let mut app = ui::tests::fixture();
        let (worker, _requests) = TdWorker::test_pair();
        begin_input(&mut app, InputMode::Send);
        app.draft = "keep".into();
        handle_ready_key(&mut app, &worker, KeyCode::Esc);
        assert!(app.input_mode == InputMode::Off && !app.composer_focus);
        assert_eq!(app.draft, "keep");
        for mode in [InputMode::Search, InputMode::Edit(1), InputMode::React(2)] {
            begin_input(&mut app, mode);
            app.draft = "temporary".into();
            assert_eq!(app.local_draft_preview(1), Some("keep"));
        }
        perform(&mut app, &worker, Action::ToggleMultiSelect);
        assert_eq!(app.draft, "keep");
        assert!(app.suspended_input.is_none());
        app.multi_select.clear();
        begin_input(&mut app, InputMode::Reply(2));
        app.draft.clear();
        begin_input(&mut app, InputMode::Search);
        app.draft = "query".into();
        assert_eq!(app.local_draft_preview(1), None);
        app.selected_chat = Some(2);
        app.open_selected();
        begin_input(&mut app, InputMode::Search);
        app.draft = "discard".into();
        begin_input(&mut app, InputMode::React(1));
        assert!(app.suspended_input.is_none() && app.draft.is_empty());
        app.selected_chat = Some(1);
        app.open_selected();
        assert!(app.input_mode == InputMode::Reply(2) && app.draft.is_empty());
    }

    #[test]
    fn keyboard_select_all_and_menu_shortcuts_match_actions() {
        let mut app = long_chat();
        let (worker, _requests) = TdWorker::test_pair();
        draw(&mut app, 80, 24);
        handle_ready_key(&mut app, &worker, KeyCode::Char('V'));
        handle_ready_key(&mut app, &worker, KeyCode::Char('a'));
        assert!(
            app.visible_messages.len() > 1
                && app
                    .visible_messages
                    .iter()
                    .all(|id| app.multi_select.contains(id))
        );
        for (key, action) in [
            ('C', Action::CommentThread),
            ('J', Action::JumpToQuote),
            ('F', Action::Folders),
            ('M', Action::ToggleMute),
            ('P', Action::TogglePin),
        ] {
            assert_eq!(ui::action_for_key(key), Some(action));
        }
        perform(&mut app, &worker, Action::Stickers);
        assert!(app.multi_select.is_empty());
    }

    fn long_chat() -> App {
        let mut app = ui::tests::fixture();
        app.store.messages = (1..=60)
            .map(|id| Message {
                id,
                text: format!("消息 {id}\n第二行中文 👋"),
                outgoing: false,
                sender: None,
                author_signature: String::new(),
                media: None,
                ..Message::default()
            })
            .collect();
        app.selected_message = Some(60);
        app
    }

    #[test]
    fn small_button_drag_activates_only_inside_original_target() {
        let mut app = ui::tests::fixture();
        let (worker, _) = TdWorker::test_pair();
        let area = Rect::new(1, 1, 3, 1);
        app.hit_targets
            .push((area, Target::Command(Action::Search)));
        for x in [4, 2] {
            event(
                &mut app,
                &worker,
                MouseEventKind::Down(MouseButton::Left),
                area,
            );
            let end = Rect::new(x, 1, 1, 1);
            event(
                &mut app,
                &worker,
                MouseEventKind::Drag(MouseButton::Left),
                end,
            );
            assert!(event(
                &mut app,
                &worker,
                MouseEventKind::Up(MouseButton::Left),
                end
            ));
            assert!(app.mouse_press.is_none());
            assert_eq!(app.input_mode == InputMode::Search, x == 2);
        }
    }
    #[test]
    fn stage5b_inline_buttons_preserve_copy_text_reject_insecure_links_and_switch_bot() {
        let mut app = ui::tests::fixture();
        let (worker, _) = TdWorker::test_pair();
        app.store
            .apply_user(&json!({"username":"examplebot"}), 37, false);
        app.store.messages[1].sender = Some(crate::store::Sender::User(37));
        let row=["CopyText","WebApp","LoginUrl","SwitchInline"].map(|name|json!({"text":"button","type":{"@type":format!("inlineKeyboardButtonType{name}"),"url":"http://example.org","text":"hello","query":"weather"}}));
        app.store.apply(&json!({"@type":"updateMessageEdited","message_id":2,"chat_id":1,"reply_markup":{"@type":"replyMarkupInlineKeyboard","rows":[row]}}));
        assert_eq!(
            app.store.messages[1].info.extras().inline_keyboard[0][0].kind,
            crate::store::InlineButtonKind::CopyText("hello".into())
        );
        for i in [1, 2] {
            perform_target(&mut app, &worker, Target::InlineButton(2, 0, i));
            assert!(app.notice.as_deref().unwrap().contains("HTTPS"));
        }
        perform_target(&mut app, &worker, Target::InlineButton(2, 0, 3));
        assert_eq!(app.draft, "@examplebot weather");
        app.store
            .apply_user(&json!({"username":"otherbot"}), 38, false);
        app.store.messages[1].info.extras_mut().via_bot_user_id = 38;
        perform_target(&mut app, &worker, Target::InlineButton(2, 0, 3));
        assert_eq!(app.draft, "@otherbot weather");
        assert!(app.composer_focus);
    }
    #[test]
    fn keyboard_and_mouse_activate_the_same_bot_callback() {
        use crate::store::{InlineButton, InlineButtonKind};
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.store.messages[1].info.extras_mut().inline_keyboard = vec![vec![
            InlineButton {
                text: "确认".into(),
                kind: InlineButtonKind::Callback("YQ==".into()),
            },
            InlineButton {
                text: "✏️ Other (type answer)".into(),
                kind: InlineButtonKind::Callback("Yg==".into()),
            },
        ]];
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        assert!(crate::menu::items(&app).any(|item| item.action == Action::InlineButtons));
        handle_ready_key(&mut app, &worker, KeyCode::Char('B'));
        assert!(app.inline_picker.is_some());
        handle_ready_key(&mut app, &worker, KeyCode::Down);
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        assert!(app.inline_picker.is_none());
        let TdCommand::Request(keyboard) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(keyboard["@type"], "getCallbackQueryAnswer");
        assert_eq!(keyboard["message_id"], 2);
        assert_eq!(keyboard["payload"]["data"], "Yg==");
        app.apply(TdEvent::Update(json!({
            "@type":"callbackQueryAnswer","@extra":keyboard["@extra"],"text":"完成"
        })));
        draw(&mut app, 80, 24);
        assert!(click(&mut app, &worker, Target::InlineButton(2, 0, 1)));
        let TdCommand::Request(mouse) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(mouse["payload"], keyboard["payload"]);
        assert_eq!(mouse["message_id"], keyboard["message_id"]);
    }

    #[test]
    fn album_navigation_switches_one_preview_and_preserves_real_message_actions() {
        use crate::store::{MediaKind, MediaRef};
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        for (id, text) in [(3, "同一条相册说明"), (4, "同一条相册说明"), (5, "")] {
            let mut message = Message {
                id,
                text: format!("[图片] {text}"),
                media: Some(MediaRef {
                    file_id: id as i32 + 100,
                    path: None,
                    kind: MediaKind::Photo,
                    detail: None,
                }),
                ..Message::default()
            };
            message.info.media_album_id = 9;
            app.store.messages.push(message);
        }
        app.store.messages.push(Message {
            id: 6,
            text: "相册后的消息".into(),
            ..Message::default()
        });
        app.selected_message = Some(2);
        handle_ready_key(&mut app, &worker, KeyCode::Char('j'));
        assert_eq!(app.selected_message, Some(3));
        draw(&mut app, 80, 24);
        assert_eq!(
            app.timeline_rows
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            [1, 2, 3, 6]
        );
        assert_eq!(app.visible_media, [103]);
        assert!(click(&mut app, &worker, Target::AlbumItem(5)));
        assert_eq!(app.selected_message, Some(5));
        draw(&mut app, 80, 24);
        assert_eq!(app.visible_media, [105]);
        handle_ready_key(&mut app, &worker, KeyCode::Char('h'));
        assert_eq!(app.selected_message, Some(4));
        handle_ready_key(&mut app, &worker, KeyCode::Char('o'));
        assert!(app.preview_message.is_none());
        assert!(app.notice.as_deref().unwrap().contains("先按 v 下载"));
        handle_ready_key(&mut app, &worker, KeyCode::Char('v'));
        assert_eq!(app.preview_message, Some(4));
        let TdCommand::Request(preview) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(preview["file_id"], 104);
        handle_ready_key(&mut app, &worker, KeyCode::Esc);
        handle_ready_key(&mut app, &worker, KeyCode::Char('r'));
        assert!(matches!(app.input_mode, InputMode::Reply(4)));
        handle_ready_key(&mut app, &worker, KeyCode::Esc);
        handle_ready_key(&mut app, &worker, KeyCode::Char('V'));
        handle_ready_key(&mut app, &worker, KeyCode::Right);
        handle_ready_key(&mut app, &worker, KeyCode::Char(' '));
        assert_eq!(app.multi_select, [4, 5]);
        handle_ready_key(&mut app, &worker, KeyCode::Char('j'));
        assert_eq!(app.selected_message, Some(6));
        handle_ready_key(&mut app, &worker, KeyCode::Char('k'));
        assert_eq!(app.selected_message, Some(3));
    }

    #[test]
    fn instant_view_card_and_text_links_open_a_scrollable_modal() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        let url = "https://telegra.ph/long-page";
        app.store.messages[1].info.extras_mut().link_preview = Some(crate::store::LinkPreview {
            url: url.into(),
            ..Default::default()
        });
        draw(&mut app, 80, 24);
        let card = target(&app, Target::InstantViewLink(2));
        let browser = target(&app, Target::PreviewLink(2));
        assert!(browser.y > card.y);
        assert!(click(&mut app, &worker, Target::InstantViewLink(2)));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request["@type"], "getWebPageInstantView");
        assert_eq!(request["url"], url);
        assert_eq!(request["only_local"], false);
        assert!(matches!(
            app.instant_view.as_ref().unwrap().state,
            crate::instant_view::State::Loading
        ));
        let paragraphs = (0..40)
            .map(|i| json!({"@type":"pageBlockParagraph","text":format!("段落 {i}")}))
            .collect::<Vec<_>>();
        assert!(
            app.apply(TdEvent::Update(json!({
                "@type":"webPageInstantView","@extra":request["@extra"],"blocks":paragraphs
            })))
            .1
        );
        draw(&mut app, 80, 24);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, target)| matches!(target, Target::Message(_)))
        );
        let page = app.instant_view.as_ref().unwrap().page;
        handle_ready_key(&mut app, &worker, KeyCode::PageDown);
        assert_eq!(app.instant_view.as_ref().unwrap().scroll, page - 1);
        handle_ready_key(&mut app, &worker, KeyCode::End);
        let reader = app.instant_view.as_ref().unwrap();
        assert_eq!(reader.scroll, reader.max_scroll);
        handle_ready_key(&mut app, &worker, KeyCode::Home);
        assert_eq!(app.instant_view.as_ref().unwrap().scroll, 0);
        let modal = target(&app, Target::Modal);
        assert!(event(&mut app, &worker, MouseEventKind::ScrollDown, modal));
        assert!(app.instant_view.as_ref().unwrap().scroll > 0);
        handle_ready_key(&mut app, &worker, KeyCode::Char('q'));
        assert!(app.instant_view.is_none());

        app.store.messages[1].info.extras_mut().link_preview = None;
        app.store.messages[1].info.extras_mut().entities = vec![crate::store::TextEntity {
            start: 0,
            end: "好".len(),
            kind: crate::store::EntityKind::TextUrl(url.into()),
        }];
        handle_ready_key(&mut app, &worker, KeyCode::Char('L'));
        assert_eq!(
            app.link_picker.as_ref().unwrap().items,
            [
                crate::store::LinkItem::InstantView(url.into()),
                crate::store::LinkItem::Url(url.into())
            ]
        );
        handle_ready_key(&mut app, &worker, KeyCode::Enter);
        assert!(app.instant_view.is_some());
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!()
        };
        app.apply(TdEvent::Update(
            json!({"@type":"error","@extra":request["@extra"],"code":404}),
        ));
        draw(&mut app, 40, 16);
        assert!(matches!(
            app.instant_view.as_ref().unwrap().state,
            crate::instant_view::State::Failed
        ));
        assert!(click(
            &mut app,
            &worker,
            Target::Command(Action::CloseInstantView)
        ));
        assert!(app.instant_view.is_none());
    }

    #[test]
    fn help_wheel_can_scroll_beyond_forty_rows() {
        let mut app = ui::tests::fixture();
        let (worker, _) = TdWorker::test_pair();
        app.show_help = true;
        draw(&mut app, 32, 16);
        let rect = target(&app, Target::Panel(Pane::Modal));
        app.modal_scroll = 45;
        assert!(event(&mut app, &worker, MouseEventKind::ScrollDown, rect));
        assert!(app.modal_scroll > 45);
        let before = app.modal_scroll;
        assert!(event(&mut app, &worker, MouseEventKind::ScrollUp, rect));
        assert!(app.modal_scroll < before);
    }

    #[test]
    fn quote_navigation_restores_position_and_retry_uses_existing_failed_message() {
        let mut app = long_chat();
        let (worker, requests) = TdWorker::test_pair();
        app.timeline_anchor = Some((58, 1));
        app.selected_message = Some(60);
        activate(&mut app, &worker, Target::ReferencedMessage(1));
        assert_eq!(app.selected_message, Some(1));
        assert!(app.reveal_message);
        perform(&mut app, &worker, Action::QuoteBack);
        assert_eq!(app.timeline_anchor, Some((58, 1)));
        assert_eq!(app.selected_message, Some(60));
        app.store.messages.last_mut().unwrap().info.sending = crate::store::Sending::Failed {
            can_retry: true,
            reason: "temporary".into(),
        };
        perform(&mut app, &worker, Action::Retry);
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!("request");
        };
        assert_eq!(request["@type"], "resendMessages");
        assert_eq!(request["message_ids"], serde_json::json!([60]));
        assert_eq!(request["paid_message_star_count"], 0);
    }

    #[test]
    fn wheel_follows_panel_and_preserves_selection_and_composer() {
        let mut app = long_chat();
        let (worker, _) = TdWorker::test_pair();
        perform(&mut app, &worker, Action::Write);
        app.draft = "未发送的消息".into();
        draw(&mut app, 80, 24);
        let panel = target(&app, Target::Panel(Pane::Timeline));
        let before = app.timeline_top;
        assert!(event(&mut app, &worker, MouseEventKind::ScrollUp, panel));
        assert_eq!(app.timeline_top, before - 3);
        assert_eq!(app.selected_message, Some(60));
        assert_eq!(app.draft, "未发送的消息");
        assert!(app.composer_focus);
        assert!(!event(&mut app, &worker, MouseEventKind::Moved, panel));
        assert!(!event(
            &mut app,
            &worker,
            MouseEventKind::Drag(MouseButton::Left),
            panel
        ));
        for id in 4..=30 {
            app.store.apply(&json!({"@type":"updateNewChat","chat":{"id":id,"title":"更多会话","positions":[{"list":{"@type":"chatListMain"},"order":100-id}]}}));
        }
        draw(&mut app, 80, 24);
        let chats = target(&app, Target::Panel(Pane::Chats));
        let top = app.timeline_top;
        assert!(event(&mut app, &worker, MouseEventKind::ScrollDown, chats));
        assert_eq!(app.chat_offset, 1);
        assert_eq!(app.timeline_top, top);
        assert_eq!(app.selected_chat, Some(1));
    }

    #[test]
    fn incoming_messages_and_older_history_keep_the_reading_anchor() {
        let mut app = long_chat();
        draw(&mut app, 80, 24);
        ui::scroll_timeline(&mut app, -12);
        draw(&mut app, 80, 24);
        let anchor = app.timeline_anchor;
        let top = app.timeline_top;
        app.apply(TdEvent::Update(json!({"@type":"updateNewMessage","message":{"id":61,"chat_id":1,"content":{"@type":"messageText","text":{"text":"最新消息"}}}})));
        draw(&mut app, 80, 24);
        assert_eq!(app.timeline_anchor, anchor);
        assert_eq!(app.timeline_top, top);
        assert_eq!(app.pending_messages, 1);
        let request = app.history_request(1, 1);
        app.apply(TdEvent::Update(json!({"@type":"messages","@extra":request["@extra"],"messages":[{"id":0,"chat_id":1,"content":{"@type":"messageText","text":{"text":"更早消息"}}}]})));
        draw(&mut app, 80, 24);
        assert_eq!(app.timeline_anchor, anchor);
        assert!(app.timeline_top > top);
        let (worker, _) = TdWorker::test_pair();
        assert!(click(&mut app, &worker, Target::Command(Action::Bottom)));
        draw(&mut app, 80, 24);
        assert!(app.timeline_anchor.is_none());
        assert_eq!(app.pending_messages, 0);
        app.apply(TdEvent::Update(json!({"@type":"updateNewMessage","message":{"id":62,"chat_id":1,"content":{"@type":"messageText","text":{"text":"跟随新消息"}}}})));
        draw(&mut app, 80, 24);
        assert_eq!(app.timeline_top, app.timeline_max);
    }

    #[test]
    fn switching_chats_preserves_drafts_and_attachment_cancel() {
        let mut app = ui::tests::fixture();
        let (worker, _) = TdWorker::test_pair();
        perform(&mut app, &worker, Action::Write);
        app.draft = "保留草稿".into();
        app.draft_cursor = 3;
        perform(&mut app, &worker, Action::File);
        draw(&mut app, 80, 24);
        assert!(app.attachments.is_some());
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| matches!(t, Target::Chat(_)))
        );
        perform(&mut app, &worker, Action::Cancel);
        assert!(app.attachments.is_none());
        assert_eq!(app.draft, "保留草稿");
        assert_eq!(app.draft_cursor, 3);
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Chat(2));
        assert!(app.draft.is_empty());
        perform(&mut app, &worker, Action::Write);
        app.draft = "另一个聊天".into();
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Chat(1));
        assert_eq!(app.draft, "保留草稿");
        assert_eq!(app.draft_cursor, 3);
        assert!(app.input_mode == InputMode::Send);
    }

    #[test]
    fn context_menu_and_delete_buttons_require_matching_release_and_isolate_background() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        draw(&mut app, 80, 24);
        let message = target(&app, Target::Message(2));
        event(
            &mut app,
            &worker,
            MouseEventKind::Down(MouseButton::Right),
            message,
        );
        assert!(event(
            &mut app,
            &worker,
            MouseEventKind::Up(MouseButton::Right),
            message
        ));
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Action(Action::Delete));
        assert_eq!(app.confirm_delete, Some(2));
        draw(&mut app, 80, 24);
        let confirm = target(&app, Target::Command(Action::Confirm));
        event(
            &mut app,
            &worker,
            MouseEventKind::Down(MouseButton::Left),
            confirm,
        );
        event(
            &mut app,
            &worker,
            MouseEventKind::Up(MouseButton::Left),
            Rect::new(0, 0, 1, 1),
        );
        assert!(requests.try_recv().is_err());
        assert_eq!(app.confirm_delete, Some(2));
        assert!(click(&mut app, &worker, Target::Command(Action::Confirm)));
        let TdCommand::Request(value) = requests.try_recv().unwrap() else {
            panic!("request");
        };
        assert_eq!(value["@type"], "deleteMessages");
        assert_eq!(value["message_ids"], json!([2]));
    }

    #[test]
    fn quick_message_menu_buttons_send_once_and_preserve_composer_draft() {
        for action in [Action::SaveMessage, Action::Repeat] {
            let mut app = crate::ui::tests::fixture();
            let (worker, requests) = TdWorker::test_pair();
            app.input_mode = InputMode::Reply(1);
            app.draft = "草稿不要丢".into();
            app.draft_cursor = 3;
            draw(&mut app, 80, 24);
            let message = target(&app, Target::Message(2));
            event(
                &mut app,
                &worker,
                MouseEventKind::Down(MouseButton::Right),
                message,
            );
            event(
                &mut app,
                &worker,
                MouseEventKind::Up(MouseButton::Right),
                message,
            );
            draw(&mut app, 80, 24);
            let button = target(&app, Target::Action(action));
            event(
                &mut app,
                &worker,
                MouseEventKind::Down(MouseButton::Left),
                button,
            );
            assert!(requests.try_recv().is_err());
            event(
                &mut app,
                &worker,
                MouseEventKind::Up(MouseButton::Left),
                button,
            );
            let TdCommand::Request(request) = requests.try_recv().expect("quick action") else {
                panic!("request")
            };
            assert_eq!(
                request["@type"],
                if action == Action::SaveMessage {
                    "getMe"
                } else {
                    "forwardMessages"
                }
            );
            event(
                &mut app,
                &worker,
                MouseEventKind::Up(MouseButton::Left),
                button,
            );
            assert!(
                requests.try_recv().is_err(),
                "stale release must not send twice"
            );
            assert!(app.action_menu.is_none());
            assert_eq!(app.draft, "草稿不要丢");
            assert_eq!(app.draft_cursor, 3);
            assert!(app.input_mode == InputMode::Reply(1));
        }
    }

    #[test]
    fn cursor_clicks_support_multiline_unicode_and_masked_authentication() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.input_mode = InputMode::Send;
        app.draft = "中👨‍👩‍👧‍👦e\u{301}\n第二行".into();
        for (width, height) in [(80, 24), (45, 18), (30, 12)] {
            draw(&mut app, width, height);
            let index = "中👨‍👩‍👧‍👦e\u{301}\n".len();
            click(&mut app, &worker, Target::Cursor(Editor::Composer, index));
            assert_eq!(app.draft_cursor, index);
        }
        handle_ready_key(&mut app, &worker, KeyCode::Char('好'));
        assert!(app.draft.ends_with("\n好第二行"));
        app.auth.on_update(&json!({"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateWaitPassword"}}));
        app.auth.paste("中👨‍👩‍👧‍👦文");
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Cursor(Editor::Auth(0), 3));
        app.auth.key(crate::text::EditKey::Char('好'));
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Command(Action::Confirm));
        let TdCommand::Request(value) = requests.try_recv().unwrap() else {
            panic!("request");
        };
        assert_eq!(value["@type"], "checkAuthenticationPassword");
        assert_eq!(value["password"], "中好👨‍👩‍👧‍👦文");
    }

    #[test]
    fn api_fields_narrow_navigation_and_disabled_mouse_work() {
        let mut app = ui::tests::fixture();
        let (worker, _) = TdWorker::test_pair();
        app.auth.begin_setup();
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Cursor(Editor::Auth(1), 0));
        assert_eq!(app.auth.setup.as_ref().unwrap().focused, 1);
        draw(&mut app, 30, 12);
        click(&mut app, &worker, Target::Command(Action::NextField));
        assert_eq!(app.auth.setup.as_ref().unwrap().focused, 0);
        app.mouse_enabled = false;
        let area = target(&app, Target::Command(Action::NextField));
        assert!(!event(
            &mut app,
            &worker,
            MouseEventKind::Up(MouseButton::Left),
            area
        ));
        assert_eq!(app.auth.setup.as_ref().unwrap().focused, 0);
    }

    #[test]
    fn recovery_mouse_buttons_and_masked_key_work_in_small_terminals() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.auth.begin_setup();
        app.auth.on_update(&json!({"@type":"error","code":400,"message":"Wrong database encryption key","@extra":"set-tdlib-parameters"}));
        app.auth.paste("secret-key");
        for (width, height) in [(110, 32), (80, 24), (45, 18), (30, 12)] {
            draw(&mut app, width, height);
            click(&mut app, &worker, Target::Cursor(Editor::Auth(2), 3));
            assert_eq!(app.auth.setup_cursors[2], 3);
            click(&mut app, &worker, Target::Command(Action::NewLogin));
            assert!(app.auth.is_new_login());
            assert!(!app.auth.take_restart());
            draw(&mut app, width, height);
            assert!(
                !app.hit_targets
                    .iter()
                    .any(|(_, target)| matches!(target, Target::Cursor(Editor::Auth(_), _)))
            );
            click(&mut app, &worker, Target::Command(Action::Back));
            assert!(app.auth.is_recovering() && !app.auth.is_new_login());
        }
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn draft_cache_is_bounded_and_scrollbar_click_reaches_edges() {
        let mut app = long_chat();
        let (worker, _) = TdWorker::test_pair();
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Scroll(Pane::Timeline, 0));
        assert_eq!(app.timeline_top, 0);
        for id in 2..=25 {
            app.input_mode = InputMode::Send;
            app.draft = "x".repeat(65536);
            app.selected_chat = Some(id);
            app.open_selected();
        }
        assert!(app.drafts.len() <= 16);
        assert!(
            app.drafts
                .iter()
                .map(|(_, saved)| saved.text.len())
                .sum::<usize>()
                <= 524288
        );
    }
    #[test]
    fn mouse_folder_switch_loads_matching_list_and_modal_isolates_chat_controls() {
        let mut app = ui::tests::fixture();
        app.store.apply(&json!({"@type":"updateChatFolders","chat_folders":[{"id":7,"name":{"text":{"text":"工作"}}}]}));
        app.store.apply(&json!({"@type":"updateChatPosition","chat_id":2,"position":{"list":{"@type":"chatListFolder","chat_folder_id":7},"order":"100"}}));
        let (worker, requests) = TdWorker::test_pair();
        draw(&mut app, 110, 32);
        click(
            &mut app,
            &worker,
            Target::Folder(crate::store::ChatList::Folder(7)),
        );
        assert_eq!(app.store.chat_ids().collect::<Vec<_>>(), vec![2]);
        assert_eq!(app.selected_chat, Some(2));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!("load request");
        };
        assert_eq!(request["chat_list"]["chat_folder_id"], 7);
        draw(&mut app, 110, 32);
        click(&mut app, &worker, Target::Command(Action::Folders));
        for (width, height) in [(110, 32), (45, 18), (30, 12)] {
            draw(&mut app, width, height);
            assert!(app.hit_targets.iter().all(|(_, target)| !matches!(
                target,
                Target::Chat(_) | Target::Message(_) | Target::Composer
            )));
            assert!(
                app.hit_targets
                    .iter()
                    .any(|(_, target)| *target == Target::Folder(crate::store::ChatList::Main))
            );
        }
        click(
            &mut app,
            &worker,
            Target::Folder(crate::store::ChatList::Main),
        );
        assert!(!app.show_folders);
        assert_eq!(app.store.selected_list, crate::store::ChatList::Main);
    }

    #[test]
    fn photo_preview_downloads_detail_on_demand_and_preserves_thumbnail() {
        let mut app = ui::tests::fixture();
        app.store.messages[1].media = Some(crate::store::MediaRef {
            file_id: 42,
            path: Some("/thumbnail.png".into()),
            kind: crate::store::MediaKind::Photo,
            detail: Some(crate::store::MediaFile {
                file_id: 43,
                path: None,
                size: 0,
                builtin_animation: false,
            }),
        });
        app.selected_message = Some(2);
        let (worker, requests) = TdWorker::test_pair();
        perform(&mut app, &worker, Action::Preview);
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!("download");
        };
        assert_eq!(request["@type"], "downloadFile");
        assert_eq!(request["file_id"], 43);
        assert!(app.requested_files.contains(&43));
        assert_eq!(
            app.store.messages[1]
                .media
                .as_ref()
                .unwrap()
                .path
                .as_deref(),
            Some("/thumbnail.png")
        );
        perform(&mut app, &worker, Action::Preview);
        assert!(requests.try_recv().is_err(), "duplicate download");
        app.apply(TdEvent::Update(json!({"@type":"updateFile","file":{"id":43,"local":{"is_downloading_completed":true,"path":"/detail.png"}}})));
        assert_eq!(
            app.store.messages[1].media.as_ref().unwrap().detail_file(),
            (43, Some("/detail.png"))
        );
        assert!(!app.requested_files.contains(&43));
    }

    #[test]
    fn inline_images_remain_with_messages_and_only_visible_files_download() {
        let mut app = ui::tests::fixture();
        for (index, message) in app.store.messages.iter_mut().enumerate() {
            message.text = format!("caption {}", message.id);
            message.media = Some(crate::store::MediaRef {
                file_id: 40 + index as i32,
                path: None,
                kind: crate::store::MediaKind::Photo,
                detail: None,
            });
        }
        draw(&mut app, 110, 40);
        assert_eq!(app.visible_media, vec![40, 41]);
        let first = target(&app, Target::Media(1));
        let second = target(&app, Target::Media(2));
        assert!(first.bottom() < second.y);
        let request = app.visible_media_download().unwrap();
        assert_eq!(request["file_id"], 40);
        assert_eq!(app.visible_media_download().unwrap()["file_id"], 41);
        assert!(app.visible_media_download().is_none());
        app.selected_message = Some(1);
        draw(&mut app, 110, 40);
        assert_eq!(target(&app, Target::Media(2)), second);
        app.store.messages.insert(
            0,
            Message {
                id: 0,
                text: "off-screen".repeat(40),
                outgoing: false,
                sender: None,
                author_signature: String::new(),
                media: Some(crate::store::MediaRef {
                    file_id: 99,
                    path: None,
                    kind: crate::store::MediaKind::Photo,
                    detail: None,
                }),
                ..Message::default()
            },
        );
        app.timeline_heights.clear();
        draw(&mut app, 110, 24);
        assert!(!app.visible_media.contains(&99));
        app.apply(TdEvent::Update(
            json!({"@type":"error","code":400,"@extra":"download:41","message":"download failed"}),
        ));
        assert!(app.failed_files.contains(&41));
        assert!(app.visible_media_download().is_none());
        let (worker, requests) = TdWorker::test_pair();
        draw(&mut app, 110, 24);
        click(&mut app, &worker, Target::Media(2));
        assert_eq!(app.preview_message, Some(2));
        assert!(!app.failed_files.contains(&41));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!("retry");
        };
        assert_eq!(request["file_id"], 41);
    }

    #[test]
    fn chat_header_buttons_receive_clicks_above_the_timeline_panel() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        draw(&mut app, 110, 32);
        click(&mut app, &worker, Target::Command(Action::Search));
        assert!(app.input_mode == InputMode::Search);
        assert!(requests.try_recv().is_err());
        perform(&mut app, &worker, Action::Cancel);
        draw(&mut app, 110, 32);
        click(&mut app, &worker, Target::Command(Action::ChatMenu));
        draw(&mut app, 110, 32);
        click(&mut app, &worker, Target::Action(Action::History));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!("history");
        };
        assert_eq!(request["@type"], "getChatHistory");
        draw(&mut app, 110, 32);
        click(&mut app, &worker, Target::Command(Action::ChatMenu));
        assert!(app.action_menu.is_some());
    }

    #[test]
    fn mouse_reply_button_targets_its_message_and_wheel_loads_history_once() {
        let mut app = long_chat();
        let (worker, requests) = TdWorker::test_pair();
        draw(&mut app, 110, 32);
        click(&mut app, &worker, Target::MessageAction(60, Action::Reply));
        assert!(app.input_mode == InputMode::Reply(60));
        assert!(requests.try_recv().is_err());
        ui::set_timeline_top(&mut app, 0);
        draw(&mut app, 110, 32);
        let timeline = target(&app, Target::Panel(Pane::Timeline));
        for _ in 0..4 {
            event(&mut app, &worker, MouseEventKind::ScrollUp, timeline);
        }
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!("history");
        };
        assert_eq!(request["@type"], "getChatHistory");
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn inline_media_selection_keeps_geometry_and_click_downloads_preview() {
        let mut app = long_chat();
        app.store.messages[59].media = Some(crate::store::MediaRef {
            file_id: 42,
            path: None,
            kind: crate::store::MediaKind::Photo,
            detail: None,
        });
        let (worker, requests) = TdWorker::test_pair();
        draw(&mut app, 110, 32);
        let area = target(&app, Target::Panel(Pane::Timeline));
        let maximum = app.timeline_max;
        app.selected_message = Some(59);
        draw(&mut app, 110, 32);
        assert_eq!(target(&app, Target::Panel(Pane::Timeline)), area);
        assert_eq!(app.timeline_max, maximum);
        app.selected_message = Some(60);
        draw(&mut app, 110, 32);
        click(&mut app, &worker, Target::Media(60));
        assert_eq!(app.preview_message, Some(60));
        let TdCommand::Request(value) = requests.try_recv().unwrap() else {
            panic!("request");
        };
        assert_eq!(value["@type"], "downloadFile");
        assert_eq!(value["file_id"], 42);
        draw(&mut app, 110, 32);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| matches!(t, Target::Message(_) | Target::Chat(_)))
        );
    }

    #[test]
    fn deleting_reading_anchor_keeps_nearby_history_and_layout_cache_survives_chat_updates() {
        let mut app = long_chat();
        draw(&mut app, 80, 24);
        ui::scroll_timeline(&mut app, -24);
        draw(&mut app, 80, 24);
        let (id, _) = app.timeline_anchor.unwrap();
        let cached = app.timeline_heights.clone();
        app.apply(TdEvent::Update(
            json!({"@type":"updateChatTitle","chat_id":1,"title":"新标题"}),
        ));
        draw(&mut app, 80, 24);
        assert_eq!(app.timeline_heights, cached);
        app.apply(TdEvent::Update(
            json!({"@type":"updateDeleteMessages","chat_id":1,"message_ids":[id]}),
        ));
        draw(&mut app, 80, 24);
        assert_eq!(app.timeline_anchor.map(|(anchor, _)| anchor), Some(id + 1));
        assert!(app.timeline_top < app.timeline_max);
    }
    #[test]
    fn drag_across_wrapped_messages_copies_original_text_and_reverse_selection() {
        let mut app = ui::tests::fixture();
        app.store.messages[0].text = "hello 中文 👨‍👩‍👧‍👦\nnext".into();
        app.store.messages[1].text = "second e\u{301} message".into();
        let (worker, requests) = TdWorker::test_pair();
        draw(&mut app, 45, 18);
        let a = Target::Text(crate::selection::Point {
            source: crate::selection::Source::Message(1),
            byte: 6,
        });
        let b = Target::Text(crate::selection::Point {
            source: crate::selection::Source::Message(2),
            byte: 6,
        });
        let from = target(&app, a);
        let to = target(&app, b);
        event(
            &mut app,
            &worker,
            MouseEventKind::Down(MouseButton::Left),
            from,
        );
        assert!(event(
            &mut app,
            &worker,
            MouseEventKind::Drag(MouseButton::Left),
            to
        ));
        event(&mut app, &worker, MouseEventKind::Up(MouseButton::Left), to);
        assert_eq!(
            crate::selection::selected_text(&app).unwrap(),
            Some("中文 👨‍👩‍👧‍👦\nnext\nsecond".into())
        );
        assert!(app.drag.is_none());
        assert!(requests.try_recv().is_err());
        draw(&mut app, 45, 18);
        // Reverse dragging selects the exact same logical range.
        event(
            &mut app,
            &worker,
            MouseEventKind::Down(MouseButton::Left),
            to,
        );
        event(
            &mut app,
            &worker,
            MouseEventKind::Drag(MouseButton::Left),
            from,
        );
        event(
            &mut app,
            &worker,
            MouseEventKind::Up(MouseButton::Left),
            from,
        );
        assert_eq!(
            crate::selection::selected_text(&app).unwrap(),
            Some("中文 👨‍👩‍👧‍👦\nnext\nsecond".into())
        );
    }

    #[test]
    fn double_click_selects_word_then_typing_replaces_and_scrollbar_drags_clamp() {
        let mut app = long_chat();
        let (worker, _) = TdWorker::test_pair();
        app.input_mode = InputMode::Send;
        app.draft = "hello 中文\nsecond".into();
        draw(&mut app, 80, 24);
        let word = Target::Cursor(Editor::Composer, 1);
        click(&mut app, &worker, word);
        draw(&mut app, 80, 24);
        click(&mut app, &worker, word);
        assert_eq!(
            crate::selection::selected_text(&app).unwrap(),
            Some("hello".into())
        );
        handle_ready_key(&mut app, &worker, KeyCode::Char('好'));
        assert_eq!(app.draft, "好 中文\nsecond");
        draw(&mut app, 80, 24);
        let bar = target(&app, Target::Scroll(Pane::Timeline, 0));
        event(
            &mut app,
            &worker,
            MouseEventKind::Down(MouseButton::Left),
            bar,
        );
        event(
            &mut app,
            &worker,
            MouseEventKind::Drag(MouseButton::Left),
            Rect::new(bar.x, 100, 1, 1),
        );
        assert_eq!(app.timeline_top, app.timeline_max);
        event(
            &mut app,
            &worker,
            MouseEventKind::Drag(MouseButton::Left),
            Rect::new(bar.x, 0, 1, 1),
        );
        assert_eq!(app.timeline_top, 0);
        event(
            &mut app,
            &worker,
            MouseEventKind::Up(MouseButton::Left),
            bar,
        );
        assert!(app.drag.is_none());
    }

    #[test]
    fn double_click_media_zoom_pan_reset_and_fallback_render() {
        let mut app = long_chat();
        // A nonexistent fixture path queues work without opening external applications.
        app.store.messages[59].media = Some(crate::store::MediaRef {
            file_id: 42,
            path: Some("/nonexistent/tg-mouse-test.png".into()),
            kind: crate::store::MediaKind::Photo,
            detail: None,
        });
        let (worker, _) = TdWorker::test_pair();
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Message(60));
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Message(60));
        assert_eq!(app.preview_message, Some(60));
        draw(&mut app, 80, 24);
        let area = app
            .hit_targets
            .iter()
            .find_map(|(_, t)| {
                if let Target::Image(r) = t {
                    Some(*r)
                } else {
                    None
                }
            })
            .unwrap();
        for _ in 0..10 {
            event(&mut app, &worker, MouseEventKind::ScrollUp, area);
        }
        assert_eq!(app.preview_view.zoom, 400);
        let origin = Rect::new(area.x + area.width / 2, area.y + area.height / 2, 1, 1);
        event(
            &mut app,
            &worker,
            MouseEventKind::Down(MouseButton::Left),
            origin,
        );
        assert!(event(
            &mut app,
            &worker,
            MouseEventKind::Drag(MouseButton::Left),
            Rect::new(origin.x + 5, origin.y + 2, 1, 1)
        ));
        assert!(app.preview_view.x < 500 && app.preview_view.y < 500);
        event(
            &mut app,
            &worker,
            MouseEventKind::Up(MouseButton::Left),
            origin,
        );
        assert!(app.drag.is_none());
        perform(&mut app, &worker, Action::ZoomReset);
        assert_eq!(app.preview_view, crate::media::View::default());
        assert!(!event(&mut app, &worker, MouseEventKind::ScrollDown, area));
        for (width, height) in [(110, 32), (45, 18), (30, 12)] {
            draw(&mut app, width, height);
        }
    }

    #[test]
    fn drag_selection_auto_scrolls_history_without_activating_buttons() {
        let mut app = long_chat();
        let (worker, _) = TdWorker::test_pair();
        draw(&mut app, 80, 24);
        ui::scroll_timeline(&mut app, -20);
        draw(&mut app, 80, 24);
        let text = app
            .hit_targets
            .iter()
            .find(|(_, t)| {
                matches!(
                    t,
                    Target::TextRow(ui::TextRowHit {
                        source: ui::RowSource::Message(_),
                        ..
                    })
                )
            })
            .unwrap()
            .0;
        let area = target(&app, Target::Panel(Pane::Timeline));
        event(
            &mut app,
            &worker,
            MouseEventKind::Down(MouseButton::Left),
            text,
        );
        event(
            &mut app,
            &worker,
            MouseEventKind::Drag(MouseButton::Left),
            Rect::new(text.x, area.bottom(), 1, 1),
        );
        let before = app.timeline_top;
        assert!(tick(&mut app));
        assert_eq!(app.timeline_top, before + 1);
        draw(&mut app, 80, 24);
        assert!(crate::selection::active(&app));
        event(
            &mut app,
            &worker,
            MouseEventKind::Up(MouseButton::Left),
            Rect::new(text.x, area.bottom(), 1, 1),
        );
        assert!(app.drag.is_none());
    }
    #[test]
    fn attachment_mouse_selection_caption_confirmation_and_draft_survive() {
        let folder = std::env::temp_dir().join(format!("tg-attach-click-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("选择我.txt");
        std::fs::write(&path, b"hello").unwrap();
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.input_mode = InputMode::Reply(2);
        app.draft = "原来的草稿".into();
        app.draft_cursor = 3;
        perform(&mut app, &worker, Action::File);
        app.attachments.as_mut().unwrap().navigate(folder.clone());
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::AttachmentEntry(1));
        assert_eq!(app.attachments.as_ref().unwrap().selected.len(), 1);
        assert!(
            requests.try_recv().is_err(),
            "selecting a file must not send it"
        );
        app.attachments.as_mut().unwrap().caption = "文件说明".into();
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Command(Action::Confirm));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(
            request["input_message_content"]["@type"],
            "inputMessageDocument"
        );
        assert_eq!(
            request["input_message_content"]["caption"]["text"],
            "文件说明"
        );
        assert_eq!(request["reply_to"]["message_id"], 2);
        assert!(app.attachments.is_none());
        assert_eq!(app.draft, "原来的草稿");
        assert_eq!(app.draft_cursor, 3);
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn sticker_grid_click_sends_tile_and_keeps_tray_open() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.sticker_picker = true;
        app.store.apply(&json!({"@type":"stickers","@extra":"recent-stickers","stickers":(1..=12).map(|id|json!({"sticker":{"id":id},"emoji":"😊","width":128,"height":128,"format":{"@type":"stickerFormatWebp"}})).collect::<Vec<_>>()}));
        draw(&mut app, 80, 24);
        let tile = target(&app, Target::Sticker(1));
        assert!(
            tile.width > 5 && tile.height >= 3,
            "stickers must be a thumbnail grid"
        );
        click(&mut app, &worker, Target::Sticker(1));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request["input_message_content"]["sticker"]["id"], 2);
        assert!(app.sticker_picker, "tray should support consecutive sends");
        while requests.try_recv().is_ok() {}
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Command(Action::StickerFavorite));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request["@type"], "addFavoriteSticker");
        assert_eq!(request["sticker"]["id"], 2);
    }

    #[test]
    fn composer_send_while_tray_is_open_sends_text_and_closing_preserves_draft() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.input_mode = InputMode::Send;
        app.draft = "草稿不能变成贴纸".into();
        app.sticker_picker = true;
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Composer);
        assert!(!app.sticker_picker);
        assert_eq!(app.draft, "草稿不能变成贴纸");
        app.sticker_picker = true;
        draw(&mut app, 80, 24);
        click(&mut app, &worker, Target::Command(Action::Submit));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!("text");
        };
        assert_eq!(
            request["input_message_content"]["@type"],
            "inputMessageText"
        );
        assert_eq!(
            request["input_message_content"]["text"]["text"],
            "草稿不能变成贴纸"
        );
        assert!(!app.sticker_picker);
        assert!(requests.try_recv().is_err());
    }
    #[test]
    fn sticker_wheel_scrolls_grid_immediately_and_click_uses_new_visible_tile() {
        let mut app = ui::tests::fixture();
        let (worker, requests) = TdWorker::test_pair();
        app.sticker_picker = true;
        app.store.apply(&json!({"@type":"stickers","@extra":"recent-stickers","stickers":(1..=60).map(|id|json!({"sticker":{"id":id},"emoji":"😊","width":128,"height":128,"format":{"@type":"stickerFormatWebp"}})).collect::<Vec<_>>()}));
        draw(&mut app, 80, 24);
        let first = target(&app, Target::Sticker(0));
        mouse(
            &mut app,
            &worker,
            MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: first.x + 1,
                row: first.y + 1,
                modifiers: KeyModifiers::NONE,
            },
        );
        draw(&mut app, 80, 24);
        assert!(
            !app.hit_targets
                .iter()
                .any(|(_, t)| *t == Target::Sticker(0)),
            "first wheel event should scroll the grid, not only change selection"
        );
        let index = app.sticker_panel.columns;
        assert_eq!(target(&app, Target::Sticker(index)), first);
        click(&mut app, &worker, Target::Sticker(index));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request["input_message_content"]["sticker"]["id"], index + 1);
    }
}
