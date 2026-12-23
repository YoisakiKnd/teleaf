//! Read the local clipboard only on request; release decoded pixels after staging.
#[cfg(target_os = "macos")]
use std::fs;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
#[cfg(target_os = "macos")]
use std::sync::atomic::Ordering;

#[cfg(any(windows, test))]
mod dib;
#[cfg(windows)]
mod windows;

pub use teleaf_core::host::ClipboardPayload as Content;
#[cfg(test)]
use teleaf_core::staging::TemporaryImage;
#[cfg(any(test, not(target_os = "macos")))]
use teleaf_core::staging::stage_image;
#[cfg(any(test, windows))]
use teleaf_core::staging::stage_pixels;
#[cfg(target_os = "macos")]
use teleaf_core::staging::temporary_file;

pub fn read(cancelled: &AtomicBool) -> Result<Content, String> {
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
}
