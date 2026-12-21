//! Terminal preferences are explicit overrides; capabilities are otherwise queried.
use base64::Engine;
use std::io::{self, Write};

#[cfg(windows)]
fn without_console_mouse(mode: u32) -> u32 {
    use windows_sys::Win32::System::Console::{
        ENABLE_EXTENDED_FLAGS, ENABLE_MOUSE_INPUT, ENABLE_QUICK_EDIT_MODE, ENABLE_WINDOW_INPUT,
    };
    // Quick Edit can suspend console input when the user clicks to select text.
    // Preserve keyboard flags and keep resize notifications available.
    (mode & !(ENABLE_MOUSE_INPUT | ENABLE_QUICK_EDIT_MODE))
        | ENABLE_EXTENDED_FLAGS
        | ENABLE_WINDOW_INPUT
}

#[cfg(windows)]
pub fn disable_console_mouse() -> io::Result<()> {
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
    };
    let mut mode = 0;
    // SAFETY: the standard input handle is borrowed, and mode is writable.
    unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE);
        if GetConsoleMode(input, &mut mode) == 0
            || SetConsoleMode(input, without_console_mouse(mode)) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn enable_console_vt_output() {
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE,
        SetConsoleMode,
    };
    let mut mode = 0;
    // SAFETY: stdout handle is borrowed, and mode is writable.
    unsafe {
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        if GetConsoleMode(output, &mut mode) != 0
            && (mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING) == 0
        {
            let _ = SetConsoleMode(output, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}

pub fn sync_output() -> bool {
    std::env::var("TG_SYNC_OUTPUT").as_deref() != Ok("0")
}
pub fn scroll_lines() -> isize {
    std::env::var("TG_SCROLL_LINES")
        .ok()
        .and_then(|s| s.parse::<isize>().ok())
        .unwrap_or(3)
        .clamp(1, 12)
}
pub fn present(key: &str) -> bool {
    std::env::var_os(key).is_some_and(|v| !v.is_empty())
}
pub fn is_tmux() -> bool {
    present("TMUX")
        || std::env::var("TERM").is_ok_and(|s| s.starts_with("tmux"))
        || std::env::var("TERM_PROGRAM").as_deref() == Ok("tmux")
}
pub fn osc52(value: &str, writer: &mut impl Write) -> Result<(), String> {
    if value.len() > 74_994 {
        return Err("文字超过终端剪贴板传输上限（74,994 字节）".into());
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(value.as_bytes());
    let sequence = format!("\x1b]52;c;{encoded}\x07");
    // tmux must forward the control string to the outer terminal.
    if is_tmux() {
        write_tmux_passthrough(writer, &sequence)
    } else {
        writer.write_all(sequence.as_bytes())
    }
    .and_then(|_| writer.flush())
    .map_err(|e| e.to_string())
}
pub fn write_tmux_passthrough(writer: &mut impl Write, sequence: &str) -> io::Result<()> {
    write!(
        writer,
        "\x1bPtmux;{}\x1b\\",
        sequence.replace('\x1b', "\x1b\x1b")
    )
}

pub fn terminal_clipboard(value: &str) -> Result<(), String> {
    osc52(value, &mut io::stdout().lock())
}
pub fn prefer_terminal_clipboard() -> bool {
    std::env::var("TG_CLIPBOARD").as_deref() == Ok("osc52")
        || (std::env::var("TG_CLIPBOARD").as_deref() != Ok("system")
            && (present("SSH_CONNECTION") || present("SSH_TTY")))
}
pub fn summary() -> String {
    let name = std::env::var("TERM_PROGRAM")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("TERM").ok())
        .unwrap_or("未知终端".into());
    format!(
        "{name} · 同步输出 {} · 滚轮 {} 行",
        if sync_output() { "开" } else { "关" },
        scroll_lines()
    )
}

// Query on the calling thread with a bounded read. A detached blocking stdin
// reader can steal later input and restore cooked mode after the TUI has started.
pub fn picker() -> ratatui_image::picker::Picker {
    // Reconnects happen after the event reader is active. Only query once.
    static STARTUP: std::sync::OnceLock<ratatui_image::picker::Picker> = std::sync::OnceLock::new();
    STARTUP.get_or_init(detect_picker).clone()
}
fn detect_picker() -> ratatui_image::picker::Picker {
    use ratatui_image::picker::cap_parser::{Parser, QueryStdioOptions, Response};
    use ratatui_image::picker::{Picker, ProtocolType};
    if present("TMUX") {
        use std::process::{Command, Stdio};
        let _ = Command::new("tmux")
            .args(["set", "-p", "allow-passthrough", "on"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let requested = std::env::var("TG_IMAGE_PROTOCOL")
        .unwrap_or("auto".into())
        .to_ascii_lowercase();
    if requested == "halfblocks" {
        return Picker::halfblocks();
    }
    let forced = match requested.as_str() {
        "kitty" => Some(ProtocolType::Kitty),
        "sixel" => Some(ProtocolType::Sixel),
        "iterm2" => Some(ProtocolType::Iterm2),
        _ => None,
    };
    if forced.is_none() && std::env::var("TERM").as_deref() == Ok("dumb") {
        return Picker::halfblocks();
    }
    let font = std::env::var("TG_CELL_SIZE")
        .ok()
        .and_then(|s| cell_size(&s))
        .or_else(|| {
            let size = crossterm::terminal::window_size().ok()?;
            cell_size(&format!(
                "{}x{}",
                size.width.checked_div(size.columns)?,
                size.height.checked_div(size.rows)?
            ))
        });
    #[allow(deprecated)]
    let mut picker = Picker::from_fontsize(font.unwrap_or(ratatui_image::FontSize::new(10, 20)));
    if let Some(protocol) = forced {
        picker.set_protocol_type(protocol);
        return picker;
    }
    let incompatible_placeholders = present("WEZTERM_EXECUTABLE")
        || present("WEZTERM_PANE")
        || present("KONSOLE_VERSION")
        || std::env::var("TERM_PROGRAM").is_ok_and(|s| s.eq_ignore_ascii_case("wezterm"))
        || std::env::var("TERM").is_ok_and(|s| s.to_ascii_lowercase().contains("wezterm"));
    let options = QueryStdioOptions {
        blacklist_protocols: if incompatible_placeholders {
            vec![ProtocolType::Kitty, ProtocolType::Sixel]
        } else {
            vec![]
        },
        ..QueryStdioOptions::default()
    };
    let query = Parser::query(is_tmux(), options);
    let mut output = io::stdout().lock();
    if output
        .write_all(query.as_bytes())
        .and_then(|_| output.flush())
        .is_err()
    {
        return picker;
    }
    drop(output);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    let mut parser = Parser::new();
    let mut protocol = None;
    let mut measured_font = None;
    let mut done = false;
    while !done && std::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        let Ok(bytes) = query_input(remaining) else {
            break;
        };
        if bytes.is_empty() {
            break;
        }
        for byte in bytes {
            for response in parser.push(char::from(byte)) {
                match response {
                    Response::Kitty if !incompatible_placeholders => {
                        protocol = Some(ProtocolType::Kitty)
                    }
                    Response::Sixel if !incompatible_placeholders && protocol.is_none() => {
                        protocol = Some(ProtocolType::Sixel)
                    }
                    Response::CellSize(Some((w, h))) => {
                        measured_font = cell_size(&format!("{w}x{h}"))
                    }
                    Response::Status => done = true,
                    _ => {}
                }
            }
        }
    }
    if !present("TG_CELL_SIZE")
        && let Some(font) = measured_font
    {
        let previous = picker.protocol_type();
        #[allow(deprecated)]
        {
            picker = Picker::from_fontsize(font);
        }
        picker.set_protocol_type(previous);
    }
    if let Some(protocol) = protocol {
        picker.set_protocol_type(protocol);
    }
    picker
}
fn cell_size(value: &str) -> Option<ratatui_image::FontSize> {
    let (w, h) = value.split_once('x')?;
    let w: u16 = w.parse().ok()?;
    let h: u16 = h.parse().ok()?;
    (w > 0 && h > 0 && w <= 256 && h <= 256).then(|| ratatui_image::FontSize::new(w, h))
}
#[cfg(unix)]
fn query_input(timeout: std::time::Duration) -> io::Result<Vec<u8>> {
    let mut descriptor = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(vec![]);
        }
        // SAFETY: poll receives one valid descriptor for a bounded duration; this
        // startup query owns stdin before crossterm's event reader is initialized.
        let ready = unsafe {
            libc::poll(
                &mut descriptor,
                1,
                remaining.as_millis().clamp(1, i32::MAX as u128) as i32,
            )
        };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if ready == 0 {
            return Ok(vec![]);
        }
        let mut bytes = vec![0u8; 256];
        // SAFETY: stdin is ready; the destination is valid for the supplied length.
        let count =
            unsafe { libc::read(libc::STDIN_FILENO, bytes.as_mut_ptr().cast(), bytes.len()) };
        if count < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        bytes.truncate(count as usize);
        return Ok(bytes);
    }
}
#[cfg(windows)]
fn query_input(timeout: std::time::Duration) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::System::Console::{
        GetStdHandle, INPUT_RECORD, KEY_EVENT, PeekConsoleInputW, ReadConsoleInputW,
        STD_INPUT_HANDLE,
    };
    // SAFETY: GetStdHandle borrows the process console handle; it is not closed.
    let input = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if std::time::Instant::now() >= deadline {
            return Ok(vec![]);
        }
        let mut record = INPUT_RECORD::default();
        let mut count = 0;
        // SAFETY: peek writes at most one initialized record and a count.
        if unsafe { PeekConsoleInputW(input, &mut record, 1, &mut count) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if count > 0 {
            // SAFETY: the query is the only reader at startup; a record is ready.
            if unsafe { ReadConsoleInputW(input, &mut record, 1, &mut count) } == 0 {
                return Err(io::Error::last_os_error());
            }
            if record.EventType == KEY_EVENT as u16 {
                // SAFETY: EventType identifies the active KeyEvent union field.
                let event = unsafe { record.Event.KeyEvent };
                // SAFETY: ReadConsoleInputW fills the UnicodeChar union field.
                let character = unsafe { event.uChar.UnicodeChar };
                if event.bKeyDown != 0 && character > 0 && character < 128 {
                    return Ok(vec![character as u8]);
                }
            }
            continue;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}
#[cfg(not(any(unix, windows)))]
fn query_input(_: std::time::Duration) -> io::Result<Vec<u8>> {
    Ok(vec![])
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn disabling_mouse_preserves_raw_keyboard_and_resize_events() {
        use windows_sys::Win32::System::Console::*;
        let raw = ENABLE_MOUSE_INPUT | ENABLE_QUICK_EDIT_MODE | ENABLE_VIRTUAL_TERMINAL_INPUT;
        let mode = super::without_console_mouse(raw);
        assert_eq!(mode & (ENABLE_MOUSE_INPUT | ENABLE_QUICK_EDIT_MODE), 0);
        assert_ne!(mode & ENABLE_VIRTUAL_TERMINAL_INPUT, 0);
        assert_ne!(mode & ENABLE_WINDOW_INPUT, 0);
        assert_eq!(
            mode & (ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT),
            0
        );
        let cooked = ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT;
        assert_eq!(super::without_console_mouse(cooked) & cooked, cooked);
    }
    #[test]
    fn clipboard_payload_encodes_controls_instead_of_executing_them() {
        let mut output = vec![];
        super::osc52("中文\x1b[31m", &mut output).unwrap();
        assert!(!output.windows(5).any(|s| s == b"[31m\x07"));
        assert!(String::from_utf8(output).unwrap().contains("5Lit5paH"));
        assert!(super::osc52(&"a".repeat(74995), &mut vec![]).is_err());
    }
}
