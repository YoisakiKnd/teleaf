//! Capabilities supplied by a desktop or sandboxed host.
use crate::staging::TemporaryImage;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Schedule a UI-thread drain. Called from worker threads after publishing results.
pub trait WakeHandle: Send + Sync + 'static {
    fn wake(&self);
}

#[derive(Default)]
pub struct NoopWaker;
impl WakeHandle for NoopWaker {
    fn wake(&self) {}
}

pub enum ClipboardPayload {
    Files(Vec<PathBuf>),
    Image(TemporaryImage),
    Text(String),
}

#[derive(Debug)]
pub enum NotifyCommand {
    Show {
        group: i64,
        chat: i64,
        title: String,
        body: String,
        silent: bool,
    },
    Remove {
        group: i64,
        chat: i64,
    },
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleEvent {
    Foreground,
    Background,
    FocusGained,
    FocusLost,
    LowMemory,
}

pub trait PlatformHost: Send + Sync + 'static {
    fn data_dir(&self) -> Result<PathBuf, String>;
    fn open_url(&self, url: &str) -> Result<(), String>;
    fn open_file(&self, path: &Path) -> Result<(), String>;
    fn read_clipboard(&self) -> Result<ClipboardPayload, String>;
    fn read_clipboard_until(
        &self,
        _cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<ClipboardPayload, String> {
        self.read_clipboard()
    }
    fn write_clipboard_text(&self, text: &str) -> Result<(), String>;
    fn send_notification(&self, cmd: NotifyCommand);
    fn take_notification_error(&self) -> Option<String> {
        None
    }
    fn waker(&self) -> Arc<dyn WakeHandle>;
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestHost(std::sync::Mutex<Option<String>>);
#[cfg(test)]
impl PlatformHost for TestHost {
    fn data_dir(&self) -> Result<PathBuf, String> {
        Err("no test directory".into())
    }
    fn open_url(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn open_file(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
    fn read_clipboard(&self) -> Result<ClipboardPayload, String> {
        self.0
            .lock()
            .unwrap()
            .clone()
            .map(ClipboardPayload::Text)
            .ok_or_else(|| "empty".into())
    }
    fn write_clipboard_text(&self, text: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(text.to_owned());
        Ok(())
    }
    fn send_notification(&self, _: NotifyCommand) {}
    fn waker(&self) -> Arc<dyn WakeHandle> {
        Arc::new(NoopWaker)
    }
}
