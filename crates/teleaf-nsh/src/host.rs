//! CoreEngine dispatches platform actions on the NSH owner thread. Mobile
//! clipboard reads cross back from the paste worker via a bounded channel.
use nsh_core::{notifications::Notification, prelude::*};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use teleaf_core::{NotifyCommand, PlatformHost, WakeHandle, host::ClipboardPayload};

struct Wake(async_channel::Sender<()>);
impl WakeHandle for Wake {
    fn wake(&self) {
        // A full channel already promises a drain. Never block a TD worker,
        // including during shutdown while the engine joins it.
        let _ = self.0.try_send(());
    }
}

pub struct NativeHost {
    #[cfg(test)]
    pub(crate) paste: Arc<std::sync::Mutex<Option<ClipboardPayload>>>,
    #[cfg(all(target_os = "windows", test))]
    pub(crate) native_win_toast: bool,
    #[cfg(target_os = "windows")]
    win_notifier: crate::win_notify::WinNotifier,
    directory: Option<PathBuf>,
    #[cfg(any(target_os = "ios", target_os = "android"))]
    clipboard: async_channel::Sender<platform::Reply>,
    wake: Arc<dyn WakeHandle>,
}
impl NativeHost {
    pub fn new(directory: Option<PathBuf>) -> (Self, async_channel::Receiver<()>) {
        let (tx, rx) = async_channel::bounded(1);
        (
            Self {
                #[cfg(test)]
                paste: Default::default(),
                #[cfg(all(target_os = "windows", test))]
                native_win_toast: false,
                #[cfg(target_os = "windows")]
                win_notifier: crate::win_notify::WinNotifier::default(),
                directory,
                #[cfg(any(target_os = "ios", target_os = "android"))]
                clipboard: platform::clipboard(),
                wake: Arc::new(Wake(tx)),
            },
            rx,
        )
    }

    #[cfg(target_os = "windows")]
    fn use_win_notifier(&self) -> bool {
        #[cfg(test)]
        {
            self.native_win_toast
        }
        #[cfg(not(test))]
        {
            true
        }
    }
}

impl PlatformHost for NativeHost {
    fn data_dir(&self) -> Result<PathBuf, String> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            std::env::var_os("TG_DATA_DIR")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .or_else(|| self.directory.clone())
                .or_else(platform::sandbox)
                .filter(|p| p.is_absolute())
                .ok_or_else(|| "应用沙盒不可用，请检查应用数据目录".into())
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        self.directory
            .clone()
            .map_or_else(teleaf_core::config::Config::data_dir, Ok)
    }
    fn waker(&self) -> Arc<dyn WakeHandle> {
        self.wake.clone()
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        if url.contains(|ch: char| ch.is_control() || ch.is_whitespace())
            || !["https://", "http://", "tg://", "mailto:", "tel:"]
                .iter()
                .any(|s| {
                    url.get(..s.len())
                        .is_some_and(|p| p.eq_ignore_ascii_case(s))
                })
        {
            return Err("不支持此链接类型".into());
        }
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            drop(nsh_core::prelude::open_url(url.to_owned()));
            Ok(())
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        platform::open(Path::new(url))
    }
    fn open_file(&self, path: &Path) -> Result<(), String> {
        platform::open(&path.canonicalize().map_err(|e| e.to_string())?)
    }
    fn read_clipboard(&self) -> Result<ClipboardPayload, String> {
        #[cfg(test)]
        if let Some(payload) = self.paste.lock().unwrap().take() {
            return Ok(payload);
        }
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            platform::read(&self.clipboard)
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        platform::read()
    }
    fn write_clipboard_text(&self, text: &str) -> Result<(), String> {
        platform::write(text)
    }
    fn send_notification(&self, cmd: NotifyCommand) {
        #[cfg(target_os = "windows")]
        if self.use_win_notifier() {
            self.win_notifier.dispatch(cmd, &self.wake);
            return;
        }
        match cmd {
            NotifyCommand::Show {
                group,
                chat,
                title,
                body,
                silent,
            } => {
                let item = Notification::new(format!("{group}:{chat}"), title, body).silent(silent);
                drop(show_notification(item));
            }
            NotifyCommand::Remove { group, chat } => close_notification(format!("{group}:{chat}")),
            NotifyCommand::Clear => close_all_notifications(),
        }
    }
    fn take_notification_error(&self) -> Option<String> {
        #[cfg(target_os = "windows")]
        if self.use_win_notifier() {
            return self.win_notifier.take_error();
        }
        None
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod platform {
    use super::*;
    use arboard::Clipboard;
    use std::cell::RefCell;
    // On X11 the clipboard owner must outlive the write. AppKit pasteboard
    // objects are thread-affine, so don't share a single handle across workers.
    thread_local! { static CLIPBOARD: RefCell<Option<Clipboard>> = const {RefCell::new(None)}; }
    fn clipboard<T>(
        f: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, String> {
        CLIPBOARD.with_borrow_mut(|slot| {
            if slot.is_none() {
                *slot = Some(Clipboard::new().map_err(|e| e.to_string())?);
            }
            f(slot.as_mut().unwrap()).map_err(|e| e.to_string())
        })
    }
    pub fn read() -> Result<ClipboardPayload, String> {
        clipboard(|c| {
            if let Ok(paths) = c.get().file_list()
                && !paths.is_empty()
            {
                return Ok(Ok(ClipboardPayload::Files(paths)));
            }
            if let Ok(image) = c.get_image() {
                return Ok(teleaf_core::staging::stage_image(
                    image.width,
                    image.height,
                    &image.bytes,
                )
                .map(ClipboardPayload::Image));
            }
            #[cfg(windows)]
            match teleaf_core::staging::read_windows_bitmap() {
                Ok(Some(image)) => return Ok(Ok(ClipboardPayload::Image(image))),
                Ok(None) => (),
                Err(error) => return Ok(Err(error)),
            }
            c.get_text().map(|s| Ok(ClipboardPayload::Text(s)))
        })?
    }
    pub fn write(text: &str) -> Result<(), String> {
        clipboard(|c| c.set_text(text))
    }
    pub fn open(path: &Path) -> Result<(), String> {
        open::that_detached(path).map_err(|e| e.to_string())
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
#[path = "mobile.rs"]
pub(crate) mod platform;

pub(crate) fn stage(bytes: &[u8]) -> Result<teleaf_core::staging::TemporaryImage, String> {
    use std::io::Write;
    use teleaf_core::staging;
    if bytes.starts_with(b"BM") {
        return staging::stage_bmp(bytes);
    }
    if bytes.len() > 32 << 20 {
        return Err("图片超过 32 MiB，请以文件发送".into());
    }
    let extension = nsh_core::platform::clipboard::image_mime(bytes)
        .and_then(nsh_core::picker::extension)
        .ok_or("不支持的图片格式")?;
    let (mut image, mut file) = staging::temporary_file(extension)?;
    file.write_all(bytes).map_err(|err| err.to_string())?;
    image.bytes = bytes.len() as u64;
    Ok(image)
}
