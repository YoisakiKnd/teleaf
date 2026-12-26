//! Bounded source decoding and generation cancellation, with optional in-worker encoding.
use crate::host::WakeHandle;
use image::{ImageDecoder, RgbaImage};
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, Seek};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct View {
    pub zoom: u16,
    /// Fraction of the preview pane occupied at fit-to-window, in thousandths.
    /// Non-gallery callers keep both axes at 1000 for proportional cropping.
    pub fit: (u16, u16),
    pub x: u16,
    pub y: u16,
    pub inline: bool,
    pub preview: bool,
    pub sticker_poster: bool,
}
impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 100,
            fit: (1000, 1000),
            x: 500,
            y: 500,
            inline: false,
            preview: false,
            sticker_poster: false,
        }
    }
}
impl View {
    pub fn preview_frame(mut self) -> Self {
        self.preview = true;
        // All unzoomed windows share the exact same decoded frame.
        if self.zoom == 100 {
            self.fit = (1000, 1000);
        }
        self
    }

    pub fn fitted_axes((w, h): (u32, u32), (vw, vh): (u32, u32)) -> (u16, u16) {
        let x = u64::from(w) * u64::from(vh);
        let y = u64::from(h) * u64::from(vw);
        if x == 0 || y == 0 {
            return (1000, 1000);
        }
        let longest = x.max(y) as f64;
        let fraction = |n: u64| (n as f64 * 1000. / longest).round() as u16;
        (fraction(x), fraction(y))
    }

    fn axis_scale(self, fit: u16) -> u32 {
        (u32::from(self.zoom.clamp(100, 400)) * u32::from(fit.min(1000))).max(100_000)
    }

    pub fn step(&mut self, direction: isize) -> bool {
        const LEVELS: [u16; 5] = [100, 150, 200, 300, 400];
        let before = *self;
        let current = LEVELS.iter().position(|z| *z == self.zoom).unwrap_or(0);
        self.zoom = LEVELS[current
            .saturating_add_signed(direction)
            .min(LEVELS.len() - 1)];
        if self.zoom == 100 {
            self.x = 500;
            self.y = 500;
        }
        before != *self
    }

    /// Pan by a signed fraction of the available travel, in thousandths.
    pub fn pan_by(&mut self, dx: i16, dy: i16) -> bool {
        if self.zoom <= 100 {
            return false;
        }
        let before = *self;
        self.x = self.x.saturating_add_signed(dx).min(1000);
        self.y = self.y.saturating_add_signed(dy).min(1000);
        before != *self
    }

    /// Apply a drag relative to the initial view; movement and size use the same units.
    pub fn pan_from(&mut self, start: Self, movement: (i32, i32), size: (u32, u32)) -> bool {
        if start.zoom <= 100 {
            return false;
        }
        let shift = |distance: i32, span: u32, pan: u16, fit: u16| {
            let overflow = start.axis_scale(fit) - 100_000;
            if overflow == 0 {
                return 500;
            }
            let delta =
                i64::from(distance) * 100_000_000 / (i64::from(span.max(1)) * i64::from(overflow));
            (i64::from(pan) - delta).clamp(0, 1000) as u16
        };
        let before = *self;
        self.x = shift(movement.0, size.0, start.x, start.fit.0);
        self.y = shift(movement.1, size.1, start.y, start.fit.1);
        before != *self
    }
}

/// File id, target width/height (in host units), and requested view.
pub type ImageKey = (i32, u16, u16, View);

pub struct DecodeJob<C = ()> {
    pub key: ImageKey,
    pub path: String,
    /// Small host-specific metadata, e.g. a reserved output slot.
    pub context: C,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DecodeProfile {
    /// Keep a small source for low-resolution displays.
    Compact,
    /// Crop large originals before downsampling to preserve zoom detail.
    Native,
}

pub struct DecodedImage {
    pub file_id: i32,
    path: String,
    pub image: image::DynamicImage,
    pub cropped_view: Option<View>,
    preview: bool,
}

pub const DECODED_BUDGET: usize = 8 * 1024 * 1024;
pub const NATIVE_PIXELS: u64 = 1_500_000;
pub const SOURCE_EDGE: u32 = 32_768;

impl DecodedImage {
    pub fn region(&self, view: View) -> (u32, u32, u32, u32) {
        let view = if self.cropped_view.is_some() {
            View::default()
        } else {
            view
        };
        crop_region(self.image.width(), self.image.height(), view)
    }
}

pub struct DecodedCache {
    profile: DecodeProfile,
    entries: VecDeque<DecodedImage>,
}

impl DecodedCache {
    pub fn new(profile: DecodeProfile) -> Self {
        Self {
            profile,
            entries: VecDeque::new(),
        }
    }

    pub fn entries(&self) -> &VecDeque<DecodedImage> {
        &self.entries
    }

    pub fn decode<C>(&mut self, job: &DecodeJob<C>) -> Result<&DecodedImage, String> {
        self.decode_while(job, || true)
    }

    fn decode_while<C>(
        &mut self,
        job: &DecodeJob<C>,
        current: impl Fn() -> bool,
    ) -> Result<&DecodedImage, String> {
        let decoded = &mut self.entries;
        if let Some(index) = decoded.iter().position(|cached| {
            cached.file_id == job.key.0
                && cached.path == job.path
                && cached.preview == job.key.3.preview
                && cached.cropped_view.is_none_or(|view| view == job.key.3)
        }) {
            let cached = decoded.remove(index).expect("image");
            decoded.push_back(cached);
        } else {
            let metadata = fs::metadata(&job.path).map_err(|error| error.to_string())?;
            if metadata.len() > 32 * 1024 * 1024 {
                return Err("图片文件超过预览限制（32 MiB），请用外部程序打开".into());
            }
            if job.key.3.sticker_poster {
                let image = crate::animation::sticker_poster(&job.path)?;
                reserve_decoded(decoded, image.as_raw().len());
                decoded.push_back(DecodedImage {
                    file_id: job.key.0,
                    path: job.path.clone(),
                    image: image.into(),
                    cropped_view: Some(job.key.3),
                    preview: true,
                });
                return Ok(decoded.back().expect("sticker poster"));
            }
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(64 * 1024 * 1024);
            limits.max_image_width = Some(SOURCE_EDGE);
            limits.max_image_height = Some(SOURCE_EDGE);
            let mut reader = image::ImageReader::open(&job.path)
                .map_err(|error| error.to_string())?
                .with_guessed_format()
                .map_err(|error| error.to_string())?;
            if reader.format() == Some(image::ImageFormat::Png) {
                let mut input = reader.into_inner();
                if let Some(source) =
                    stream_large_png(&mut input, self.profile, job, decoded, current)?
                {
                    decoded.push_back(source);
                    return Ok(decoded.back().expect("streamed PNG"));
                }
                input.rewind().map_err(|e| e.to_string())?;
                reader = image::ImageReader::with_format(input, image::ImageFormat::Png);
            }
            reader.limits(limits.clone());
            let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
            let (width, height) = decoder.dimensions();
            check_dimensions(width, height)?;
            // Reclaim old decoded sources before allocating a new large original.
            // Evicting only after decode lets both source working sets overlap.
            reserve_decoded(
                decoded,
                (u64::from(width) * u64::from(height) * 4).min(DECODED_BUDGET as u64) as usize,
            );
            limits
                .reserve(decoder.total_bytes())
                .map_err(|error| error.to_string())?;
            decoder
                .set_limits(limits)
                .map_err(|error| error.to_string())?;
            let orientation = decoder
                .orientation()
                .unwrap_or(image::metadata::Orientation::NoTransforms);
            let mut image =
                image::DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
            image.apply_orientation(orientation);
            let (width, height) = (image.width(), image.height());
            let (image, cropped_view) = if self.profile == DecodeProfile::Compact {
                let (w, h) = bounded_pixels(width, height, 768, 768 * 768);
                let image = if (w, h) == (width, height) {
                    image
                } else {
                    image::DynamicImage::ImageRgba8(crate::resample::crop_resize(
                        &image,
                        (0, 0, width, height),
                        w,
                        h,
                    ))
                };
                (image, None)
            } else if u64::from(image.width()) * u64::from(image.height()) * 4
                <= DECODED_BUDGET as u64
            {
                // Retain enough source detail for zoom instead of permanently shrinking
                // every image to 1024 px before its crop is known.
                (image, None)
            } else {
                let view = job.key.3;
                let (x, y, width, height) = crop_region(image.width(), image.height(), view);
                let (w, h) = bounded_pixels(width, height, 2048, NATIVE_PIXELS);
                (
                    image::DynamicImage::ImageRgba8(crate::resample::crop_resize(
                        &image,
                        (x, y, width, height),
                        w,
                        h,
                    )),
                    Some(view),
                )
            };
            // Keep RGB/grayscale sources in their compact 8-bit layouts. Only
            // higher-precision formats need conversion to fit the cache budget.
            let image = match image {
                image::DynamicImage::ImageRgb8(_)
                | image::DynamicImage::ImageRgba8(_)
                | image::DynamicImage::ImageLuma8(_)
                | image::DynamicImage::ImageLumaA8(_) => image,
                other => image::DynamicImage::ImageRgba8(other.into_rgba8()),
            };
            decoded.push_back(DecodedImage {
                file_id: job.key.0,
                path: job.path.clone(),
                image,
                cropped_view,
                preview: job.key.3.preview,
            });
            while decoded.len() > 2
                || decoded
                    .iter()
                    .map(|cached| cached.image.as_bytes().len())
                    .sum::<usize>()
                    > DECODED_BUDGET
            {
                decoded.pop_front();
            }
        }
        Ok(decoded.back().expect("decoded"))
    }
}

fn check_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width > SOURCE_EDGE
        || height > SOURCE_EDGE
        || u64::from(width) * u64::from(height) > 16_000_000
    {
        return Err("图片像素过大，请用外部程序打开".into());
    }
    Ok(())
}

// For a large PNG the full source can be 64 MiB even though the final
// preview fits in 6 MiB. Decode only a sliding window of scanlines. Keep
// the existing image decoder for orientation, high bit depths and Adam7.
fn stream_large_png<C>(
    input: impl BufRead + Seek,
    profile: DecodeProfile,
    job: &DecodeJob<C>,
    decoded: &mut VecDeque<DecodedImage>,
    current: impl Fn() -> bool,
) -> Result<Option<DecodedImage>, String> {
    let mut decoder = png::Decoder::new_with_limits(
        input,
        png::Limits {
            bytes: 8 * 1024 * 1024,
        },
    );
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::EXPAND);
    let info = decoder.read_header_info().map_err(|e| e.to_string())?;
    let (w, h) = (info.width, info.height);
    check_dimensions(w, h)?;
    if w as usize * h as usize * 4 <= DECODED_BUDGET
        || info.interlaced
        || info.bit_depth != png::BitDepth::Eight
    {
        return Ok(None);
    }
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    if reader.info().exif_metadata.is_some() || reader.info().animation_control.is_some() {
        return Ok(None);
    }
    let channels = match reader.output_color_type() {
        (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
        (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
        _ => return Ok(None),
    };
    let view = job.key.3;
    let ((x, y, width, height), edge, pixels, cropped_view) = match profile {
        DecodeProfile::Native => (crop_region(w, h, view), 2048, NATIVE_PIXELS, Some(view)),
        DecodeProfile::Compact => ((0, 0, w, h), 768, 768 * 768, None),
    };
    let size = bounded_pixels(width, height, edge, pixels);
    reserve_decoded(decoded, size.0 as usize * size.1 as usize * 4);
    let mut line = vec![0; w as usize * channels];
    let mut read = |dst: &mut [u8]| -> Result<(), String> {
        if !current() {
            return Err("预览已取消".into());
        }
        if reader
            .read_row(&mut line)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Err("PNG 像素数据不完整".into());
        }
        let start = x as usize * channels;
        dst.copy_from_slice(&line[start..start + dst.len()]);
        Ok(())
    };
    for _ in 0..y {
        read(&mut [])?;
    }
    let image = crate::resample::scanlines((width, height), size, channels, &mut read)?;
    // A cropped preview must not accept a truncated tail or bad checksum.
    for _ in y + height..h {
        read(&mut [])?;
    }
    reader.finish().map_err(|e| e.to_string())?;
    Ok(Some(DecodedImage {
        file_id: job.key.0,
        path: job.path.clone(),
        image: image.into(),
        cropped_view,
        preview: view.preview,
    }))
}

fn reserve_decoded(decoded: &mut VecDeque<DecodedImage>, incoming: usize) {
    while decoded.len() >= 2
        || decoded
            .iter()
            .map(|cached| cached.image.as_bytes().len())
            .sum::<usize>()
            + incoming
            > DECODED_BUDGET
    {
        if decoded.pop_front().is_none() {
            break;
        }
    }
}

fn crop_region(width: u32, height: u32, view: View) -> (u32, u32, u32, u32) {
    let visible = |pixels: u32, fit| {
        (u64::from(pixels) * 100_000 / u64::from(view.axis_scale(fit))).max(1) as u32
    };
    let crop_width = visible(width, view.fit.0);
    let crop_height = visible(height, view.fit.1);
    let x = (width - crop_width) * u32::from(view.x.min(1000)) / 1000;
    let y = (height - crop_height) * u32::from(view.y.min(1000)) / 1000;
    (x, y, crop_width, crop_height)
}

fn bounded_pixels(width: u32, height: u32, edge: u32, pixels: u64) -> (u32, u32) {
    let ratio = (f64::from(edge) / f64::from(width.max(height)))
        .min((pixels as f64 / (u64::from(width) * u64::from(height)).max(1) as f64).sqrt())
        .min(1.0);
    (
        ((f64::from(width) * ratio) as u32).max(1),
        ((f64::from(height) * ratio) as u32).max(1),
    )
}

#[derive(Default)]
pub struct Epochs {
    chat: AtomicU64,
    preview: AtomicU64,
}

impl Epochs {
    pub fn close_preview(&self) {
        self.preview.fetch_add(1, Ordering::Relaxed);
    }

    pub fn switch_chat(&self) {
        self.chat.fetch_add(1, Ordering::Relaxed);
    }

    pub fn for_view(&self, view: View) -> (u64, u64) {
        (
            self.chat.load(Ordering::Relaxed),
            if view.preview {
                self.preview.load(Ordering::Relaxed)
            } else {
                0
            },
        )
    }

    pub fn refresh_decoded(&self, previous: &mut (u64, u64), decoded: &mut DecodedCache) {
        let current = self.for_view(View {
            preview: true,
            ..View::default()
        });
        if previous.0 != current.0 {
            decoded.entries.clear();
        } else if previous.1 != current.1 {
            decoded.entries.retain(|image| !image.preview);
        }
        *previous = current;
    }
}

const QUEUE_CAPACITY: usize = 2;
const DECODE_IDLE: Duration = Duration::from_secs(30);

enum Work<C> {
    Prepare(DecodeJob<C>, (u64, u64)),
    Wake,
}

pub enum DecodeOutcome<T> {
    Ready(Result<T, String>),
    Missing(String),
    Superseded,
    Cancelled,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SubmitError {
    Full,
    Disconnected,
}

/// One worker with two bounded queues. Every accepted key gets an acknowledgement,
/// even when a newer view replaces it or its chat/preview is no longer active.
pub struct ImageDecoderPool<T = RgbaImage, C = ()> {
    jobs: SyncSender<Work<C>>,
    epochs: Arc<Epochs>,
    finished: Receiver<(ImageKey, (u64, u64), DecodeOutcome<T>)>,
}

impl ImageDecoderPool {
    /// Return fitted RGBA pixels. Target dimensions are in pixels for this backend.
    pub fn new(waker: Option<Arc<dyn WakeHandle>>) -> Self {
        Self::with_encoder(DecodeProfile::Native, waker, |job, source| {
            let (_, w, h, view) = job.key;
            let region = source.region(view);
            let (w, h) = crate::resample::fit(region.2, region.3, u32::from(w), u32::from(h));
            let (w, h) = bounded_pixels(w, h, 2048, NATIVE_PIXELS);
            Ok(crate::resample::crop_resize(&source.image, region, w, h))
        })
    }
}

impl<T: Send + 'static, C: Send + 'static> ImageDecoderPool<T, C> {
    /// Borrow the cached source on the worker rather than queueing a second pixel copy.
    pub fn with_encoder(
        profile: DecodeProfile,
        waker: Option<Arc<dyn WakeHandle>>,
        encode: impl Fn(&DecodeJob<C>, &DecodedImage) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let (jobs, job_receiver) = mpsc::sync_channel::<Work<C>>(QUEUE_CAPACITY);
        let (result_sender, finished) = mpsc::sync_channel(QUEUE_CAPACITY);
        let epochs = Arc::new(Epochs::default());
        let worker_epochs = Arc::clone(&epochs);
        thread::spawn(move || {
            let publish = |key, epoch, result| {
                if result_sender.send((key, epoch, result)).is_err() {
                    return false;
                }
                if let Some(waker) = &waker {
                    waker.wake();
                }
                true
            };
            let mut decoded = DecodedCache::new(profile);
            let mut previous = (0, 0);
            loop {
                // Once the cache is empty there is no more idle work. A job
                // or channel disconnect wakes the worker without polling.
                let first = if decoded.entries.is_empty() {
                    let Ok(work) = job_receiver.recv() else {
                        return;
                    };
                    work
                } else {
                    match job_receiver.recv_timeout(DECODE_IDLE) {
                        Ok(work) => work,
                        Err(RecvTimeoutError::Timeout) => {
                            decoded.entries.clear();
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                };
                worker_epochs.refresh_decoded(&mut previous, &mut decoded);
                // Drain at most the queue capacity. Superseded jobs still
                // acknowledge their keys and host resources.
                let mut batch = VecDeque::<(DecodeJob<C>, (u64, u64))>::new();
                for work in std::iter::once(first)
                    .chain(std::iter::from_fn(|| job_receiver.try_recv().ok()).take(QUEUE_CAPACITY))
                {
                    let Work::Prepare(job, epoch) = work else {
                        continue;
                    };
                    if let Some(index) = batch.iter().position(|(old, _)| {
                        old.key.0 == job.key.0
                            && old.key.1 == job.key.1
                            && old.key.2 == job.key.2
                            && old.key.3.inline == job.key.3.inline
                            && old.key.3.preview == job.key.3.preview
                    }) {
                        let (old, epoch) = batch.remove(index).expect("job");
                        if !publish(old.key, epoch, DecodeOutcome::Superseded) {
                            return;
                        }
                    }
                    batch.push_back((job, epoch));
                }
                for (job, epoch) in batch {
                    worker_epochs.refresh_decoded(&mut previous, &mut decoded);
                    let result = if worker_epochs.for_view(job.key.3) == epoch {
                        let result = decoded
                            .decode_while(&job, || worker_epochs.for_view(job.key.3) == epoch)
                            .and_then(|source| encode(&job, source));
                        // Check on this worker, only on failure. Never classify
                        // corrupt data, size limits or permissions as eviction.
                        if result.is_err()
                            && job.key.0 > 0
                            && matches!(std::path::Path::new(&job.path).try_exists(), Ok(false))
                        {
                            DecodeOutcome::Missing(job.path)
                        } else {
                            DecodeOutcome::Ready(result)
                        }
                    } else {
                        DecodeOutcome::Cancelled
                    };
                    worker_epochs.refresh_decoded(&mut previous, &mut decoded);
                    if !publish(job.key, epoch, result) {
                        return;
                    }
                }
            }
        });
        Self {
            jobs,
            epochs,
            finished,
        }
    }

    pub fn try_submit(&self, job: DecodeJob<C>) -> Result<(), SubmitError> {
        let epoch = self.epochs.for_view(job.key.3);
        self.jobs
            .try_send(Work::Prepare(job, epoch))
            .map_err(|error| match error {
                TrySendError::Full(_) => SubmitError::Full,
                TrySendError::Disconnected(_) => SubmitError::Disconnected,
            })
    }

    pub fn try_recv(&self) -> Result<(ImageKey, DecodeOutcome<T>), TryRecvError> {
        let (key, epoch, result) = self.finished.try_recv()?;
        // Also invalidate results which were already in the queue when the view closed.
        let result = if epoch == self.epochs.for_view(key.3) {
            result
        } else {
            DecodeOutcome::Cancelled
        };
        Ok((key, result))
    }

    pub fn epochs(&self) -> &Epochs {
        &self.epochs
    }

    pub fn close_preview(&self) {
        self.epochs.close_preview();
        let _ = self.jobs.try_send(Work::Wake);
    }

    pub fn switch_chat(&self) {
        self.epochs.switch_chat();
        let _ = self.jobs.try_send(Work::Wake);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pan_clamps_to_available_travel_and_resets_at_fit() {
        let mut view = View::default();
        assert!(!view.pan_by(100, 0));
        assert!(view.step(2));
        assert!(view.pan_from(view, (20, -20), (100, 50)));
        assert_eq!((view.x, view.y), (300, 900));
        assert!(view.pan_by(-500, 500));
        assert_eq!((view.x, view.y), (0, 1000));
        assert!(view.step(-2));
        assert_eq!(view, View::default());
    }

    #[test]
    fn fitted_zoom_uses_empty_space_before_cropping_each_axis() {
        for (source, expected) in [((1200, 600), (800, 600)), ((600, 1200), (600, 800))] {
            let viewport = (500, 500);
            let start = View {
                fit: View::fitted_axes(source, viewport),
                zoom: 150,
                ..View::default()
            };
            let mut view = start;
            assert!(view.pan_from(start, (250, 250), viewport));
            let (x, y, w, h) = crop_region(source.0, source.1, view);
            assert_eq!((x, y, w, h), (0, 0, expected.0, expected.1));
            assert_eq!(
                (view.x, view.y),
                if source.0 > source.1 {
                    (0, 500)
                } else {
                    (500, 0)
                }
            );
            view.zoom = 300;
            assert_eq!(crop_region(source.0, source.1, view).2, 400);
            assert_eq!(crop_region(source.0, source.1, view).3, 400);
        }
    }

    #[test]
    fn large_png_stream_preserves_zoom_and_cancels_without_caching_partial_pixels() {
        let original = image::RgbaImage::from_fn(2049, 1024, |x, y| {
            image::Rgba([x as u8, y as u8, (x * y) as u8, (x + y) as u8])
        });
        let file = crate::staging::stage_image(2049, 1024, original.as_raw()).unwrap();
        let view = View {
            preview: true,
            zoom: 300,
            x: 1000,
            y: 0,
            ..View::default()
        };
        let job = DecodeJob {
            key: (29, 1440, 1440, view),
            path: file.path.to_string_lossy().into_owned(),
            context: (),
        };
        let mut cache = DecodedCache::new(DecodeProfile::Native);
        let lines = std::cell::Cell::new(0);
        assert!(
            cache
                .decode_while(&job, || {
                    lines.set(lines.get() + 1);
                    lines.get() < 5
                })
                .is_err()
        );
        assert_eq!(lines.get(), 5);
        assert!(cache.entries().is_empty());
        let source = cache.decode(&job).unwrap();
        let (x, y, w, h) = crop_region(2049, 1024, view);
        assert_eq!(source.cropped_view, Some(view));
        assert_eq!(
            source.image.as_bytes(),
            image::imageops::crop_imm(&original, x, y, w, h)
                .to_image()
                .as_raw()
        );
        let tail = fs::metadata(&file.path).unwrap().len() - 24;
        fs::OpenOptions::new()
            .write(true)
            .open(&file.path)
            .unwrap()
            .set_len(tail)
            .unwrap();
        let mut cache = DecodedCache::new(DecodeProfile::Native);
        assert!(cache.decode(&job).is_err());
        assert!(cache.entries().is_empty());
    }

    #[test]
    fn native_decoder_wakes_after_publish_and_rejects_queued_stale_frames() {
        struct Signal(mpsc::Sender<()>);
        impl WakeHandle for Signal {
            fn wake(&self) {
                self.0.send(()).unwrap();
            }
        }
        let (tx, rx) = mpsc::channel();
        let pool = ImageDecoderPool::new(Some(Arc::new(Signal(tx))));
        let file = crate::staging::stage_image(2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
        let path = file.path.to_string_lossy().into_owned();
        let submit = |preview| {
            let view = View {
                preview,
                zoom: 200,
                x: 1000,
                ..View::default()
            };
            pool.try_submit(DecodeJob {
                key: (1, 1, 1, view),
                path: path.clone(),
                context: (),
            })
            .unwrap();
            rx.recv_timeout(Duration::from_secs(3)).unwrap();
        };
        submit(false);
        submit(true);
        pool.close_preview();
        let (_, DecodeOutcome::Ready(Ok(image))) = pool.try_recv().unwrap() else {
            panic!("inline frame was not ready after wake");
        };
        assert_eq!(image.as_raw(), &[0, 255, 0, 255]);
        assert!(matches!(pool.try_recv(), Ok((_, DecodeOutcome::Cancelled))));
        submit(false);
        pool.switch_chat();
        assert!(matches!(pool.try_recv(), Ok((_, DecodeOutcome::Cancelled))));
        drop(file);
        submit(false);
        assert!(matches!(
            pool.try_recv(),
            Ok((_, DecodeOutcome::Missing(missing))) if missing == path
        ));
    }
}
