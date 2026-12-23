use super::*;
use std::{sync::mpsc, time::Duration};

#[cfg(target_os = "ios")]
pub fn sandbox() -> Option<PathBuf> {
    nsh_core::data_dir().or_else(|| {
        Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/teleaf"))
    })
}

#[cfg(target_os = "android")]
pub fn sandbox() -> Option<PathBuf> {
    // NSH resolves filesDir/nsh/<app id> on the engine thread.
    nsh_core::data_dir()
}

#[cfg(target_os = "android")]
pub fn open(path: &Path) -> Result<(), String> {
    // NSH grants a content URI, never a file:// URL.
    drop(open_path(path.to_owned()));
    Ok(())
}

#[cfg(target_os = "ios")]
pub fn open(path: &Path) -> Result<(), String> {
    // NSH 0.10.1's iOS FileRequest handler supports OpenDialog, not OpenPath.
    // Present the system share/export sheet over the requesting NSH surface.
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_foundation::{NSArray, NSString, NSURL};
    use objc2_ui_kit::UIActivityViewController;
    let path = path.to_str().ok_or("文件路径无效")?.to_owned();
    drop(run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(parent) = nsh_platform_ios::presenting_controller(mtm) else {
            return;
        };
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
        let items = NSArray::<objc2::runtime::AnyObject>::from_slice(&[&url]);
        // SAFETY: the array contains a file NSURL, a supported activity item.
        let sheet = unsafe {
            UIActivityViewController::initWithActivityItems_applicationActivities(
                UIActivityViewController::alloc(mtm),
                &items,
                None,
            )
        };
        if let Some(popover) = sheet.popoverPresentationController() {
            let Some(view) = parent.view() else { return };
            popover.setSourceView(Some(&view));
            popover.setSourceRect(view.bounds());
        }
        parent.presentViewController_animated_completion(&sheet, true, None);
    }));
    Ok(())
}

pub fn write(text: &str) -> Result<(), String> {
    drop(set_clipboard_text(text.to_owned()));
    Ok(())
}

pub(super) enum Paste {
    Text(String),
    Image(String),
    Files(Vec<String>),
}
pub(super) type Reply = mpsc::SyncSender<Paste>;

// Only perform NSH operations on the owner. File I/O and decoding run on
// core's existing clipboard worker; no block_on on the engine/UI thread.
pub(super) fn clipboard() -> async_channel::Sender<Reply> {
    let (tx, rx) = async_channel::bounded::<Reply>(1);
    spawn(async move {
        while let Ok(reply) = rx.recv().await {
            let files = clipboard_files().await;
            let paste = if !files.is_empty() {
                Paste::Files(files)
            } else if let Some(image) = clipboard_image().await {
                Paste::Image(image.url)
            } else {
                Paste::Text(clipboard_text().await)
            };
            let _ = reply.try_send(paste);
        }
    });
    tx
}

pub(super) fn read(requests: &async_channel::Sender<Reply>) -> Result<ClipboardPayload, String> {
    let (tx, rx) = mpsc::sync_channel(1);
    requests.try_send(tx).map_err(|_| "剪贴板忙")?;
    match rx
        .recv_timeout(Duration::from_secs(30))
        .map_err(|_| "无法读取剪贴板")?
    {
        Paste::Text(s) if s.is_empty() => Err("剪贴板为空或没有读取权限".into()),
        Paste::Text(s) => Ok(ClipboardPayload::Text(s)),
        Paste::Files(urls) => {
            teleaf_core::attachments::parse_paths(&urls.join("\n"), Path::new("/"))
                .map(ClipboardPayload::Files)
        }
        Paste::Image(url) => {
            let (_, bytes) =
                nsh_core::platform::clipboard::decode_data_uri(&url).ok_or("图片格式无效")?;
            stage(&bytes).map(ClipboardPayload::Image)
        }
    }
}
