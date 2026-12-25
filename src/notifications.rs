//! TDLib decides which messages notify; the UI never polls chats for alerts.
use std::collections::VecDeque;
use std::io::{self, Write};
use std::time::Duration;

mod transport;
use transport::Backend;

use teleaf_core::host::NotifyCommand as Command;

#[derive(Default)]
struct Pending {
    commands: VecDeque<Command>,
    closed: bool,
}
#[derive(Default)]
struct Queue {
    pending: std::sync::Mutex<Pending>,
    wake: std::sync::Condvar,
}
struct Sender(std::sync::Arc<Queue>, bool);
struct Receiver(std::sync::Arc<Queue>);
fn channel(by_chat: bool) -> (Sender, Receiver) {
    let queue = std::sync::Arc::<Queue>::default();
    (Sender(queue.clone(), by_chat), Receiver(queue))
}
use teleaf_core::notifications::{State as Policy, enqueue};
impl Sender {
    fn send(&self, command: Command) -> Result<(), Command> {
        let mut pending = self.0.pending.lock().unwrap();
        if pending.closed {
            return Err(command);
        }
        enqueue(&mut pending.commands, command, self.1);
        self.0.wake.notify_one();
        Ok(())
    }
}
impl Receiver {
    fn recv_timeout(&self, timeout: Duration) -> Result<Command, ()> {
        let pending = self.0.pending.lock().unwrap();
        let (mut pending, _) = self
            .0
            .wake
            .wait_timeout_while(pending, timeout, |q| q.commands.is_empty() && !q.closed)
            .unwrap();
        if let Some(command) = pending.commands.pop_front() {
            return Ok(command);
        }
        // Close under the same lock so concurrent dispatch restarts the worker.
        pending.closed = true;
        Err(())
    }
}
impl Drop for Sender {
    fn drop(&mut self) {
        self.0.pending.lock().unwrap().closed = true;
        self.0.wake.notify_one();
    }
}
impl Drop for Receiver {
    fn drop(&mut self) {
        self.0.pending.lock().unwrap().closed = true;
    }
}

pub struct State {
    pub enabled: bool,
    backend: Backend,
    terminal_queue: VecDeque<Command>,
    setup_error: Option<String>,
    worker: Option<Sender>,
    errors: Option<std::sync::mpsc::Receiver<String>>,
    wake: Option<std::sync::Arc<dyn teleaf_core::WakeHandle>>,
    account: String,
    #[cfg(target_os = "linux")]
    history: std::sync::Arc<std::sync::Mutex<native::History>>,
}

impl Default for State {
    fn default() -> Self {
        let (backend, setup_error) = match Backend::detect() {
            Ok(backend) => (backend, None),
            Err(error) => (Backend::Off, Some(error)),
        };
        let enabled = backend != Backend::Off
            && match std::env::var("TG_NOTIFICATIONS").as_deref() {
                Ok("0") => false,
                Ok("1") => true,
                _ => crate::config::Preferences::load()
                    .notifications_enabled
                    .unwrap_or_else(|| backend.defaults_on()),
            };
        Self {
            enabled,
            backend,
            setup_error,
            terminal_queue: VecDeque::new(),
            worker: None,
            errors: None,
            wake: None,
            #[cfg(target_os = "linux")]
            history: Default::default(),
            account: {
                use std::hash::{Hash, Hasher};
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                crate::config::Config::data_dir().ok().hash(&mut hash);
                format!("{:016x}", hash.finish())
            },
        }
    }
}

impl State {
    pub fn with_waker(wake: std::sync::Arc<dyn teleaf_core::WakeHandle>) -> Self {
        Self {
            wake: Some(wake),
            ..Self::default()
        }
    }
    pub fn policy(&self) -> Policy {
        Policy::new(
            self.enabled,
            self.backend != Backend::Off,
            self.backend == Backend::Native,
            self.backend.replaces_by_chat(),
        )
    }
    pub fn flush(&mut self, state: &mut Policy) {
        for cmd in state.drain() {
            self.dispatch(cmd)
        }
    }
    pub fn write_pending(&mut self, writer: &mut impl Write) -> io::Result<()> {
        if let Backend::Terminal(terminal) = self.backend {
            let mut wrote = false;
            while let Some(command) = self.terminal_queue.pop_front() {
                wrote |= terminal.write(writer, &command, &self.account)?;
            }
            if wrote {
                writer.flush()?;
            }
        }
        Ok(())
    }

    pub fn dispatch(&mut self, command: Command) {
        use std::sync::mpsc;
        if self.backend == Backend::Off {
            return;
        }
        if matches!(self.backend, Backend::Terminal(_)) {
            enqueue(&mut self.terminal_queue, command, true);
            return;
        }
        let command = if let Some(worker) = &self.worker {
            match worker.send(command) {
                Ok(()) => return,
                Err(command) => command,
            }
        } else {
            command
        };
        let (sender, receiver) = channel(self.backend.replaces_by_chat());
        let (errors, error_receiver) = mpsc::sync_channel(1);
        let thread_errors = errors.clone();
        let thread_wake = self.wake.clone();
        let account = self.account.clone();
        let hook = if let Backend::Hook(argv) = &self.backend {
            Some(argv.clone())
        } else {
            None
        };
        #[cfg(target_os = "linux")]
        let history = self.history.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("teleaf-notifications".into())
            .spawn(move || {
                let result = if let Some(argv) = hook {
                    let mut result = Ok(());
                    while let Ok(command) = receiver.recv_timeout(Duration::from_secs(30)) {
                        result = transport::run_hook(&argv, &command, Duration::from_secs(2));
                        if result.is_err() {
                            break;
                        }
                    }
                    result
                } else {
                    #[cfg(target_os = "linux")]
                    {
                        native::run(receiver, &account, &history)
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        native::run(receiver, &account)
                    }
                };
                if let Err(error) = result {
                    let _ = thread_errors.try_send(format!("桌面通知不可用：{error}"));
                    if let Some(wake) = &thread_wake {
                        wake.wake();
                    }
                }
            })
        {
            let _ = errors.try_send(format!("无法启动通知线程：{error}"));
            if let Some(wake) = &self.wake {
                wake.wake();
            }
            self.errors = Some(error_receiver);
            return;
        }
        let _ = sender.send(command);
        self.worker = Some(sender);
        self.errors = Some(error_receiver);
    }

    pub fn poll_error(&mut self) -> Option<String> {
        if let Some(error) = self.setup_error.take() {
            return Some(error);
        }
        if let Some(error) = self
            .errors
            .as_ref()
            .and_then(|errors| errors.try_recv().ok())
        {
            self.enabled = false;
            self.worker = None;
            return Some(error);
        }
        None
    }
}

pub const fn supported() -> bool {
    true
}

pub fn test_notification() -> Result<&'static str, String> {
    let backend = Backend::detect()?;
    let label = backend.label();
    let command = Command::Show {
        group: 1,
        chat: 1,
        title: "Teleaf 通知测试".into(),
        body: "通知已连接。此测试无需登录。".into(),
        silent: label != "Terminal BEL",
    };
    match backend {
        Backend::Off => {}
        Backend::Terminal(terminal) => {
            let mut stdout = io::stdout().lock();
            terminal
                .write(&mut stdout, &command, "teleaf-test")
                .and_then(|_| stdout.flush())
                .map_err(|e| e.to_string())?;
        }
        Backend::Hook(argv) => transport::run_hook(&argv, &command, Duration::from_secs(2))?,
        Backend::Native => {
            let (sender, receiver) = channel(false);
            sender.send(command).map_err(|_| "通知队列已关闭")?;
            drop(sender);
            #[cfg(target_os = "linux")]
            native::run(receiver, "teleaf-test", &Default::default())?;
            #[cfg(not(target_os = "linux"))]
            native::run(receiver, "teleaf-test")?;
        }
    }
    Ok(label)
}

#[cfg(windows)]
mod native;
#[cfg(target_os = "linux")]
#[path = "notifications/linux.rs"]
mod native;
#[cfg(not(any(windows, target_os = "linux")))]
mod native {
    pub(super) fn run(_: super::Receiver, _: &str) -> Result<(), String> {
        Err("这个平台暂不支持桌面通知".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn withdrawals_survive_saturation_and_group_updates_replace_atomically() {
        let (sender, receiver) = channel(false);
        for group in 1..=90 {
            sender.send(Command::Remove { group, chat: 5 }).unwrap();
        }
        for group in 1..=90 {
            assert!(
                matches!(receiver.recv_timeout(Duration::ZERO),Ok(Command::Remove{group:g,..}) if g==group)
            );
        }
    }
    #[test]
    fn state_starts_without_notification_worker() {
        let state = State::default();
        assert!(state.worker.is_none() && state.errors.is_none());
    }
    #[test]
    fn focused_withdrawal_reaches_terminal() {
        let mut t = State {
            backend: Backend::Terminal(transport::Terminal::test_osc99()),
            ..Default::default()
        };
        t.dispatch(Command::Remove { group: 3, chat: 7 });
        let mut output = Vec::new();
        t.write_pending(&mut output).unwrap();
        assert!(
            String::from_utf8(output)
                .unwrap()
                .ends_with("-7:p=close;\x07")
        );
    }
}
