//! Private, short-lived files shared by clipboard and photo preparation.
use std::fs::{self, OpenOptions};
use std::path::PathBuf;

mod dib;
#[cfg(windows)]
mod windows;

fn stage_bitmap(image: image::DynamicImage) -> Result<TemporaryImage, String> {
    stage_pixels(
        image.width() as usize,
        image.height() as usize,
        image.as_bytes(),
        image.color(),
    )
}

/// Native Windows paste wraps CF_DIB in a BMP file header. Normalize it
/// losslessly before selecting the attachment, not during photo submission.
pub fn stage_bmp(bytes: &[u8]) -> Result<TemporaryImage, String> {
    stage_bitmap(dib::bmp(bytes)?)
}

#[cfg(windows)]
pub fn read_windows_bitmap() -> Result<Option<TemporaryImage>, String> {
    windows::read_dib()?.map(stage_bitmap).transpose()
}

pub const MAX_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_FILES: usize = 1024;

// Mobile workers cannot query the UI runtime. In particular Android's
// process temp_dir() need not be writable by the application UID.
#[cfg(any(target_os = "android", target_os = "ios"))]
static CACHE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn set_mobile_cache(path: PathBuf) -> Result<(), String> {
    fs::create_dir_all(&path).map_err(|err| err.to_string())?;
    if CACHE.get_or_init(|| path.clone()) != &path {
        return Err("应用缓存目录不匹配".into());
    }
    Ok(())
}

#[derive(Debug)]
pub struct TemporaryImage {
    pub path: PathBuf,
    pub bytes: u64,
    // A Windows TEMP directory may use an 8.3 alias while the picker
    // returns a long name with a verbatim prefix. Resolve our file once
    // on the staging worker, never probe a TDLib path on the UI thread.
    canonical: Option<PathBuf>,
}
impl TemporaryImage {
    pub fn matches_path(&self, path: &str) -> bool {
        let path = std::path::Path::new(path);
        if self.path.file_name() != path.file_name() {
            return false;
        }
        let matches = |candidate: &std::path::Path| {
            #[cfg(windows)]
            if let (Some(a), Some(b)) = (candidate.to_str(), path.to_str()) {
                let prefix = r"\\?\";
                return a
                    .strip_prefix(prefix)
                    .unwrap_or(a)
                    .eq_ignore_ascii_case(b.strip_prefix(prefix).unwrap_or(b));
            }
            candidate == path
        };
        matches(&self.path) || self.canonical.as_deref().is_some_and(matches)
    }
}
impl Drop for TemporaryImage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn remaining_budget<'a>(files: impl IntoIterator<Item = &'a TemporaryImage>) -> (u64, usize) {
    files
        .into_iter()
        .fold((MAX_BYTES, MAX_FILES), |(bytes, count), file| {
            (bytes.saturating_sub(file.bytes), count.saturating_sub(1))
        })
}

pub fn stage_image(
    width: usize,
    height: usize,
    pixels_rgba: &[u8],
) -> Result<TemporaryImage, String> {
    stage_pixels(width, height, pixels_rgba, image::ColorType::Rgba8)
}

pub fn stage_pixels(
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
    if extension.is_empty() || !extension.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("暂存文件扩展名无效".into());
    }
    let mut random = [0u8; 16];
    getrandom::getrandom(&mut random).map_err(|e| e.to_string())?;
    let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let prefix = if extension == "png" {
        "teleaf-clipboard"
    } else {
        "teleaf-attachment"
    };
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let directory = CACHE.get().ok_or("应用缓存目录不可用")?;
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let directory = std::env::temp_dir();
    let path = directory.join(format!("{prefix}-{name}.{extension}"));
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
    let canonical = path.canonicalize().ok().filter(|full| *full != path);
    Ok((
        TemporaryImage {
            path,
            canonical,
            bytes: 0,
        },
        file,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_counts_files_and_bytes_and_unlinks_on_drop() {
        let mut image = stage_image(1, 1, &[0, 0, 0, 255]).unwrap();
        let path = image.path.clone();
        assert_eq!(image.bytes, fs::metadata(&path).unwrap().len());
        let files = std::iter::repeat_n(&image, MAX_FILES);
        assert_eq!(
            remaining_budget(files),
            (MAX_BYTES - image.bytes * MAX_FILES as u64, 0)
        );
        image.bytes = MAX_BYTES + 1;
        assert_eq!(remaining_budget([&image]), (0, MAX_FILES - 1));
        drop(image);
        assert!(!path.exists());
    }
}
