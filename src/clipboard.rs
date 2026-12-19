//! Read the local clipboard only on request; release decoded pixels after staging.
use std::fs::{self, OpenOptions};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::InputMode;

#[cfg(any(windows, test))]
mod dib;
#[cfg(windows)]
mod windows;

pub enum Content {
    Files(Vec<PathBuf>),
    Image(TemporaryImage),
    Text(String),
}

pub struct TemporaryImage {
    pub path: PathBuf,
    pub bytes: u64,
}
impl Drop for TemporaryImage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

type ResultMessage = (i64, InputMode, Result<Content, String>);
#[derive(Default)]
pub struct State {
    pending: Option<Receiver<ResultMessage>>,
    busy: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    completed: std::collections::VecDeque<(i64, i64)>,
    submitted: Vec<Upload>,
    upload_id: u64,
}
struct Upload {
    tag: String,
    chat: i64,
    files: Vec<Arc<TemporaryImage>>,
    pending: Vec<(i64, bool)>,
}

impl State {
    #[cfg(test)]
    pub fn queued(chat: i64, mode: InputMode, content: Content) -> Self {
        let (sender, receiver) = mpsc::sync_channel(1);
        sender
            .send((chat, mode, Ok(content)))
            .unwrap_or_else(|_| panic!("test channel"));
        let mut state = Self::default();
        state.pending = Some(receiver);
        state
    }

    pub fn start(&mut self, chat: i64, mode: InputMode) -> bool {
        if self.pending.is_some() || self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        self.pending = Some(receiver);
        self.cancelled = Arc::default();
        let cancelled = Arc::clone(&self.cancelled);
        let busy = Arc::clone(&self.busy);
        std::thread::spawn(move || {
            let result = read(&cancelled);
            busy.store(false, Ordering::Release);
            let _ = sender.send((chat, mode, result));
        });
        true
    }
    pub fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.pending = None;
    }
    pub fn poll(&mut self) -> Option<ResultMessage> {
        match self.pending.as_ref()?.try_recv() {
            Ok(result) => {
                self.pending = None;
                Some(result)
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }
    pub fn budget(&self, queue: &[Arc<TemporaryImage>]) -> (u64, usize) {
        let files = self
            .submitted
            .iter()
            .flat_map(|upload| &upload.files)
            .chain(queue);
        let (bytes, count) = files.fold((0, 0), |(bytes, count), file| {
            (bytes + file.bytes, count + 1)
        });
        (
            (256_u64 * 1024 * 1024).saturating_sub(bytes),
            1024_usize.saturating_sub(count),
        )
    }

    pub fn can_stage(&self, queue: &[Arc<TemporaryImage>], image: &TemporaryImage) -> bool {
        let (bytes, count) = self.budget(queue);
        count > 0 && image.bytes <= bytes
    }

    pub fn upload_tag(&mut self) -> String {
        self.upload_id = self.upload_id.wrapping_add(1);
        format!("attachment:{}", self.upload_id)
    }

    pub fn submitted(&mut self, tag: String, files: Vec<Arc<TemporaryImage>>) {
        self.submitted.push(Upload {
            tag,
            files,
            chat: 0,
            pending: Vec::new(),
        });
    }

    pub fn observe_upload(&mut self, value: &serde_json::Value) {
        let kind = value["@type"].as_str();
        if let Some(tag) = value["@extra"].as_str()
            && let Some(index) = self.submitted.iter().position(|upload| upload.tag == tag)
        {
            let upload = &mut self.submitted[index];
            let messages: &[serde_json::Value] = match kind {
                Some("message") => std::slice::from_ref(value),
                Some("messages") => value["messages"].as_array().map_or(&[], Vec::as_slice),
                _ => &[],
            };
            for message in messages {
                if matches!(
                    message["sending_state"]["@type"].as_str(),
                    Some("messageSendingStatePending" | "messageSendingStateFailed")
                ) && let (Some(chat), Some(id)) =
                    (message["chat_id"].as_i64(), message["id"].as_i64())
                {
                    if self.completed.contains(&(chat, id)) {
                        continue;
                    }
                    upload.chat = chat;
                    upload.pending.push((
                        id,
                        message["sending_state"]["@type"] == "messageSendingStateFailed",
                    ));
                }
            }
            if upload.pending.is_empty() {
                self.submitted.remove(index);
            }
            self.prune_failed();
        } else if kind == Some("updateMessageSendFailed")
            && let (Some(chat), Some(old)) = (
                value["message"]["chat_id"].as_i64(),
                value["old_message_id"].as_i64(),
            )
            && let Some(index) = self
                .submitted
                .iter()
                .position(|u| u.chat == chat && u.pending.iter().any(|(id, _)| *id == old))
        {
            let mut upload = self.submitted.remove(index);
            let new = value["message"]["id"].as_i64().unwrap_or(old);
            for pending in &mut upload.pending {
                if pending.0 == old {
                    *pending = (new, true);
                }
            }
            self.submitted.push(upload);
            self.prune_failed();
        } else if kind == Some("updateMessageSendSucceeded")
            && let (Some(chat), Some(id)) = (
                value["message"]["chat_id"].as_i64(),
                value["old_message_id"].as_i64(),
            )
        {
            self.complete(chat, id);
        } else if kind == Some("updateDeleteMessages")
            && let (Some(chat), Some(ids)) =
                (value["chat_id"].as_i64(), value["message_ids"].as_array())
        {
            for id in ids.iter().filter_map(|v| v.as_i64()) {
                self.complete(chat, id);
            }
        }
    }
    // Only evict albums whose remaining items have all failed. Keep active
    // uploads under the separate staging budget, even during retry storms.
    fn prune_failed(&mut self) {
        let (mut count, mut bytes) = (0, 0);
        for index in (0..self.submitted.len()).rev() {
            let upload = &self.submitted[index];
            if upload.pending.is_empty() || upload.pending.iter().any(|(_, failed)| !failed) {
                continue;
            }
            count += 1;
            bytes += upload.files.iter().map(|file| file.bytes).sum::<u64>();
            if count > 64 || (count > 1 && bytes > 128 * 1024 * 1024) {
                self.submitted.remove(index);
            }
        }
    }
    fn complete(&mut self, chat: i64, id: i64) {
        if self.completed.len() >= 1024 {
            self.completed.pop_front();
        }
        self.completed.push_back((chat, id));
        self.submitted.retain_mut(|upload| {
            if upload.chat == chat && !upload.pending.is_empty() {
                upload.pending.retain(|(pending, _)| *pending != id);
                return !upload.pending.is_empty();
            }
            true
        });
        self.prune_failed();
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn read(cancelled: &AtomicBool) -> Result<Content, String> {
    if ["SSH_CONNECTION", "SSH_TTY"]
        .iter()
        .any(|key| crate::terminal::present(key))
    {
        return Err("SSH 无法读取本机图片剪贴板；请先传文件，再拖入/粘贴远端路径".into());
    }
    read_local(cancelled)
}

#[cfg(not(target_os = "macos"))]
fn read_local(_: &AtomicBool) -> Result<Content, String> {
    let mut clipboard = arboard::Clipboard::new()
        .map_err(|e| format!("无法读取系统剪贴板：{e}；可拖入/粘贴文件路径"))?;
    if let Ok(paths) = clipboard.get().file_list()
        && !paths.is_empty()
    {
        return Ok(Content::Files(paths));
    }
    if let Ok(image) = clipboard.get_image() {
        return stage_image(image.width, image.height, &image.bytes).map(Content::Image);
    }
    // arboard reads PNG / CF_DIBV5 on Windows. Some screenshot tools only
    // provide CF_DIB, or an invalid PNG alongside a valid bitmap.
    #[cfg(windows)]
    let dib_error = match windows::read_dib() {
        Ok(Some(image)) => {
            return stage_pixels(
                image.width() as usize,
                image.height() as usize,
                image.as_bytes(),
                image.color(),
            )
            .map(Content::Image);
        }
        Ok(None) => None,
        Err(error) => Some(error),
    };
    let text = clipboard.get_text().map_err(|_| {
        #[cfg(windows)]
        if let Some(error) = dib_error {
            return error;
        }
        "剪贴板没有可用图片、文件或文字；可拖入文件路径".to_owned()
    })?;
    if text.len() > 262144 {
        return Err("剪贴板文字过长，请减少到 256 KiB 以内".into());
    }
    Ok(Content::Text(text))
}

// AppKit is loaded by a short-lived system helper, keeping it out of Teleaf's
// startup and idle RSS. Clipboard contents are data, never executable source.
#[cfg(target_os = "macos")]
const MAC_SCRIPT: &str = r#"
ObjC.import('AppKit');
function present(value) { return value && ObjC.unwrap(value) != null; }
function readClipboard(pb, destination) {
    var items = pb.pasteboardItems, paths = [];
    if (present(items)) {
        for (var i = 0; i < items.count; ++i) {
            var value = items.objectAtIndex(i).stringForType('public.file-url');
            if (present(value)) {
                var url = $.NSURL.URLWithString(value);
                if (present(url) && url.isFileURL) paths.push(ObjC.unwrap(url.path));
                if (paths.length > 10) return {error: '一次最多选择 10 个文件'};
            }
        }
    }
    if (paths.length) return {kind: 'files', paths: paths};
    var data = pb.dataForType('public.png');
    function nonempty(data) { return present(data) && Number(data.length) > 0; }
    var types = ['public.tiff', 'public.jpeg', 'public.heic'];
    for (var i = 0; !nonempty(data) && i < types.length; ++i) {
        var bytes = pb.dataForType(types[i]);
        if (!nonempty(bytes) || Number(bytes.length) > 67108864) continue;
        var bitmap = $.NSBitmapImageRep.imageRepWithData(bytes);
        if (!present(bitmap)) {
            var image = $.NSImage.alloc.initWithData(bytes);
            if (present(image)) bitmap = $.NSBitmapImageRep.imageRepWithData(image.TIFFRepresentation);
        }
        if (!present(bitmap)) continue;
        if (bitmap.pixelsWide * bitmap.pixelsHigh > 16000000)
            return {error: '剪贴板图片超过 1600 万像素；请以原文件发送'};
        data = bitmap.representationUsingTypeProperties(4, $.NSDictionary.dictionary);
    }
    if (nonempty(data)) {
        if (data.length > 67108864) return {error: '剪贴板图片过大；请以原文件发送'};
        if (!data.writeToFileAtomically(destination, false)) return {error: '无法暂存图片'};
        return {kind: 'image'};
    }
    var text = pb.stringForType('public.utf8-plain-text');
    if (present(text)) {
        if (text.lengthOfBytesUsingEncoding($.NSUTF8StringEncoding) > 262144)
            return {error: '剪贴板文字过长，请减少到 256 KiB 以内'};
        return {kind: 'text', text: ObjC.unwrap(text)};
    }
    return {error: '剪贴板没有可用图片、文件或文字；可拖入文件路径'};
}
function run(argv) { return JSON.stringify(readClipboard($.NSPasteboard.generalPasteboard, argv[0])); }
"#;

#[cfg(target_os = "macos")]
fn read_local(cancelled: &AtomicBool) -> Result<Content, String> {
    read_macos_cancel(MAC_SCRIPT, &[], cancelled)
}

#[cfg(target_os = "macos")]
#[cfg(test)]
fn read_macos(script: &str, arguments: &[&std::path::Path]) -> Result<Content, String> {
    read_macos_cancel(script, arguments, &AtomicBool::default())
}

#[cfg(target_os = "macos")]
fn read_macos_cancel(
    script: &str,
    arguments: &[&std::path::Path],
    cancelled: &AtomicBool,
) -> Result<Content, String> {
    let (mut staged, file) = temporary_file("png")?;
    drop(file);
    use std::io::Read;
    use std::process::Stdio;
    let mut child = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", script, "--"])
        .arg(&staged.path)
        .args(arguments)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "无法启动系统剪贴板读取；可拖入/粘贴文件路径")?;
    let stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        stdout
            .take(2 * 1024 * 1024)
            .read_to_end(&mut data)
            .map(|_| data)
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None)
                if !cancelled.load(Ordering::Acquire) && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(15))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("剪贴板读取超时或已取消".into());
            }
        }
    };
    let data = reader
        .join()
        .ok()
        .and_then(Result::ok)
        .ok_or("剪贴板读取失败")?;
    if !status.success() {
        return Err("系统剪贴板读取失败；可拖入/粘贴文件路径".into());
    }
    let value: serde_json::Value =
        serde_json::from_slice(&data).map_err(|_| "系统剪贴板返回了无效数据")?;
    if let Some(error) = value["error"].as_str() {
        return Err(error.into());
    }
    match value["kind"].as_str() {
        Some("files") => Ok(Content::Files(
            value["paths"]
                .as_array()
                .ok_or("无效的剪贴板文件列表")?
                .iter()
                .filter_map(|v| v.as_str().map(PathBuf::from))
                .collect(),
        )),
        Some("text") => {
            let text = value["text"].as_str().ok_or("无效的剪贴板文字")?;
            if text.len() > 262144 {
                return Err("剪贴板文字过长，请减少到 256 KiB 以内".into());
            }
            Ok(Content::Text(text.into()))
        }
        Some("image") => {
            let (width, height) = image::ImageReader::open(&staged.path)
                .map_err(|e| e.to_string())?
                .into_dimensions()
                .map_err(|_| "剪贴板图片无法读取")?;
            if width == 0
                || height == 0
                || u64::from(width) * u64::from(height) > 16_000_000
                || width > 32768
                || height > 32768
            {
                return Err("剪贴板图片超过 1600 万像素；请以原文件发送".into());
            }
            staged.bytes = fs::metadata(&staged.path).map_err(|e| e.to_string())?.len();
            Ok(Content::Image(staged))
        }
        _ => Err("系统剪贴板返回了未知格式".into()),
    }
}

#[cfg(any(test, not(target_os = "macos")))]
fn stage_image(width: usize, height: usize, pixels_rgba: &[u8]) -> Result<TemporaryImage, String> {
    stage_pixels(width, height, pixels_rgba, image::ColorType::Rgba8)
}

#[cfg(any(test, not(target_os = "macos")))]
fn stage_pixels(
    width: usize,
    height: usize,
    pixels: &[u8],
    color: image::ColorType,
) -> Result<TemporaryImage, String> {
    if !matches!(color, image::ColorType::Rgb8 | image::ColorType::Rgba8) {
        return Err("不支持的剪贴板像素格式".into());
    }
    let count = width.checked_mul(height).ok_or("剪贴板图片尺寸过大")?;
    if count == 0 || count > 16_000_000 || width > 32768 || height > 32768 {
        return Err("剪贴板图片超过 1600 万像素；请保存为文件后以原文件发送".into());
    }
    if pixels.len() != count * usize::from(color.channel_count()) {
        return Err("剪贴板图片像素数据不完整".into());
    }
    let (mut staged, file) = temporary_file("png")?;
    use image::ImageEncoder;
    image::codecs::png::PngEncoder::new(file)
        .write_image(pixels, width as u32, height as u32, color.into())
        .map_err(|e| format!("无法编码剪贴板图片：{e}"))?;
    staged.bytes = fs::metadata(&staged.path).map_err(|e| e.to_string())?.len();
    Ok(staged)
}

pub fn temporary_file(extension: &str) -> Result<(TemporaryImage, fs::File), String> {
    let mut random = [0u8; 16];
    getrandom::getrandom(&mut random).map_err(|e| e.to_string())?;
    let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let prefix = if extension == "png" {
        "teleaf-clipboard"
    } else {
        "teleaf-attachment"
    };
    let path = std::env::temp_dir().join(format!("{prefix}-{name}.{extension}"));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(&path)
        .map_err(|e| format!("无法暂存图片：{e}"))?;
    Ok((TemporaryImage { path, bytes: 0 }, file))
}

#[cfg(test)]
pub fn test_image() -> TemporaryImage {
    stage_image(1, 1, &[255, 0, 0, 255]).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_private_pasteboard_reads_images_files_and_text_without_touching_user_clipboard() {
        let source = test_image();
        let script = format!(
            "{MAC_SCRIPT}\nfunction run(argv) {{ var pb = $.NSPasteboard.pasteboardWithUniqueName; pb.setDataForType($.NSData.dataWithContentsOfFile(argv[1]), 'public.png'); return JSON.stringify(readClipboard(pb, argv[0])); }}"
        );
        let Content::Image(image) = read_macos(&script, &[&source.path]).unwrap() else {
            panic!("image")
        };
        assert_eq!(
            image::open(&image.path).unwrap().into_rgba8().as_raw(),
            &[255, 0, 0, 255]
        );
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&image.path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let script = format!(
            "{MAC_SCRIPT}\nfunction run(argv) {{ var pb = $.NSPasteboard.pasteboardWithUniqueName; var bitmap = $.NSBitmapImageRep.imageRepWithData($.NSData.dataWithContentsOfFile(argv[1])); pb.setDataForType($.NSData.data, 'public.png'); pb.setDataForType(bitmap.TIFFRepresentation, 'public.tiff'); return JSON.stringify(readClipboard(pb, argv[0])); }}"
        );
        let Content::Image(image) = read_macos(&script, &[&source.path]).unwrap() else {
            panic!("TIFF image")
        };
        assert_eq!(
            image::open(&image.path).unwrap().into_rgba8().as_raw(),
            &[255, 0, 0, 255]
        );
        let script = format!(
            "{MAC_SCRIPT}\nfunction run(argv) {{ var pb = $.NSPasteboard.pasteboardWithUniqueName; pb.writeObjects($.NSArray.arrayWithObject($.NSURL.fileURLWithPath(argv[1]))); return JSON.stringify(readClipboard(pb, argv[0])); }}"
        );
        let Content::Files(files) = read_macos(&script, &[&source.path]).unwrap() else {
            panic!("files")
        };
        assert_eq!(files, vec![source.path.clone()]);
        let script = format!(
            "{MAC_SCRIPT}\nfunction run(argv) {{ var pb = $.NSPasteboard.pasteboardWithUniqueName; pb.setStringForType('文字 $(not-code)', 'public.utf8-plain-text'); return JSON.stringify(readClipboard(pb, argv[0])); }}"
        );
        let Content::Text(text) = read_macos(&script, &[]).unwrap() else {
            panic!("text")
        };
        assert_eq!(text, "文字 $(not-code)");
        let script = format!(
            "{MAC_SCRIPT}\nfunction run(argv) {{ var pb = $.NSPasteboard.pasteboardWithUniqueName; pb.setStringForType('界'.repeat(87382), 'public.utf8-plain-text'); return JSON.stringify(readClipboard(pb, argv[0])); }}"
        );
        assert!(read_macos(&script, &[]).err().unwrap().contains("256 KiB"));
    }

    #[test]
    fn retry_and_early_album_completion_keep_only_live_files() {
        use serde_json::json;
        let mut state = State::default();
        let image = test_image();
        let path = image.path.clone();
        state.submitted("album".into(), vec![Arc::new(image)]);
        state.observe_upload(&json!({"@type":"updateMessageSendSucceeded","old_message_id":1,"message":{"chat_id":7}}));
        state.observe_upload(&json!({"@type":"messages","@extra":"album","messages":[{"chat_id":7,"id":1,"sending_state":{"@type":"messageSendingStatePending"}},{"chat_id":7,"id":2,"sending_state":{"@type":"messageSendingStatePending"}}]}));
        state.observe_upload(
            &json!({"@type":"updateMessageSendFailed","old_message_id":2,"message":{"chat_id":7}}),
        );
        assert!(path.exists());
        state
            .observe_upload(&json!({"@type":"updateDeleteMessages","chat_id":7,"message_ids":[2]}));
        assert!(!path.exists());
    }
    #[test]
    fn cancelled_read_drops_late_temporary_files_and_staging_is_bounded() {
        let mut state = State::default();
        let (sender, receiver) = mpsc::sync_channel(1);
        state.pending = Some(receiver);
        state.cancel();
        let image = test_image();
        let path = image.path.clone();
        drop(sender.send((1, InputMode::Off, Ok(Content::Image(image)))));
        assert!(!path.exists());
        let mut image = test_image();
        image.bytes = 256 * 1024 * 1024 + 1;
        assert!(!state.can_stage(&[], &image));
    }

    #[test]
    fn clipboard_pixels_stage_losslessly_and_files_live_through_submission() {
        let pixels = [255, 0, 0, 255, 0, 0, 255, 128];
        let image = stage_image(2, 1, &pixels).unwrap();
        let path = image.path.clone();
        assert_eq!(image::open(&path).unwrap().into_rgba8().as_raw(), &pixels);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let mut state = State::default();
        assert!(state.can_stage(&[], &image));
        state.submitted("attachment:1".into(), vec![Arc::new(image)]);
        assert!(path.exists());
        drop(state);
        assert!(!path.exists());
        assert!(stage_image(20_000, 20_000, &[]).is_err());
        assert!(stage_image(2, 1, &[0; 4]).is_err());
    }
}
