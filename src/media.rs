//! Decode and encode only requested images, off the UI thread.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

use image::ImageDecoder;
use ratatui::layout::Size;
use ratatui_image::Resize;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use ratatui_image::sliced::SlicedProtocol;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct View {
    pub zoom: u16,
    pub x: u16,
    pub y: u16,
    pub inline: bool,
    pub preview: bool,
}
impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 100,
            x: 500,
            y: 500,
            inline: false,
            preview: false,
        }
    }
}
impl View {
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
}
type Key = (i32, u16, u16, View);
struct DecodedImage {
    file_id: i32,
    path: String,
    image: image::DynamicImage,
    cropped_view: Option<View>,
    preview: bool,
}
type Decoded = VecDeque<DecodedImage>;
const DECODED_BUDGET: usize = 8 * 1024 * 1024;
const NATIVE_PIXELS: u64 = 1_500_000;
const SOURCE_EDGE: u32 = 32_768;

struct Job {
    key: Key,
    path: String,
    kitty_id: u32,
}

enum Encoded {
    Regular(Protocol, usize),
    Inline(SlicedProtocol, usize),
}
impl Encoded {
    fn regular(&self) -> Option<&Protocol> {
        if let Self::Regular(image, _) = self {
            Some(image)
        } else {
            None
        }
    }
    fn inline(&self) -> Option<&SlicedProtocol> {
        if let Self::Inline(image, _) = self {
            Some(image)
        } else {
            None
        }
    }
    fn weight(&self) -> usize {
        match self {
            Self::Regular(_, bytes) | Self::Inline(_, bytes) => *bytes,
        }
    }
}

const ENCODED_BUDGET: usize = 12 * 1024 * 1024;

#[derive(Default)]
struct Epochs {
    chat: AtomicU64,
    preview: AtomicU64,
}

impl Epochs {
    fn for_view(&self, view: View) -> (u64, u64) {
        (
            self.chat.load(Ordering::Relaxed),
            if view.preview {
                self.preview.load(Ordering::Relaxed)
            } else {
                0
            },
        )
    }

    fn refresh_decoded(&self, previous: &mut (u64, u64), decoded: &mut Decoded) {
        let current = self.for_view(View {
            preview: true,
            ..View::default()
        });
        if previous.0 != current.0 {
            decoded.clear();
        } else if previous.1 != current.1 {
            decoded.retain(|image| !image.preview);
        }
        *previous = current;
    }
}

enum Work {
    Prepare(Job, (u64, u64)),
    Wake,
}

struct Finished {
    key: Key,
    epoch: (u64, u64),
    result: Option<Result<Encoded, String>>,
}

pub struct MediaManager {
    picker: Picker,
    pub animation: crate::animation::Player,
    animation_image: Option<(i32, usize, Size, Protocol)>,
    pub inline_animations: crate::animation::InlinePool,
    inline_animation_images:
        [Option<(i32, usize, Size, SlicedProtocol)>; crate::animation::MAX_INLINE_SLOTS],
    jobs: SyncSender<Work>,
    epochs: Arc<Epochs>,
    prune_next_frame: bool,
    idle_deadline: Option<Instant>,
    finished: Receiver<Finished>,
    pending: HashSet<Key>,
    failed: HashSet<Key>,
    cache: HashMap<Key, Encoded>,
    recent: VecDeque<Key>,
    cache_bytes: usize,
    visible: HashSet<Key>,
    frame_pinning: bool,
    kitty_slots: HashMap<Key, u32>,
    is_kitty: bool,
    pub last_error: Option<String>,
    pub protocol_name: String,
}

impl MediaManager {
    pub fn new() -> Self {
        let picker = crate::terminal::picker();
        Self::from_picker(picker)
    }

    pub(crate) fn from_picker(picker: Picker) -> Self {
        let protocol_name = format!("{:?}", picker.protocol_type());
        let is_kitty = picker.protocol_type() == ProtocolType::Kitty;
        let animation_picker = picker.clone();
        let (jobs, job_receiver) = mpsc::sync_channel::<Work>(2);
        let (result_sender, finished) = mpsc::sync_channel::<Finished>(2);
        let epochs = Arc::new(Epochs::default());
        let worker_epochs = Arc::clone(&epochs);
        thread::spawn(move || {
            let mut decoded = Decoded::new();
            let mut previous = (0, 0);
            loop {
                let first = match job_receiver.recv_timeout(Duration::from_secs(30)) {
                    Ok(work) => work,
                    Err(RecvTimeoutError::Timeout) => {
                        decoded.clear();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                worker_epochs.refresh_decoded(&mut previous, &mut decoded);
                // Drain at most the queue capacity. Superseded jobs still
                // acknowledge their keys and terminal image slots.
                let mut batch = VecDeque::<(Job, (u64, u64))>::new();
                for work in std::iter::once(first)
                    .chain(std::iter::from_fn(|| job_receiver.try_recv().ok()).take(2))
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
                        if result_sender
                            .send(Finished {
                                key: old.key,
                                epoch,
                                result: None,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    batch.push_back((job, epoch));
                }
                for (job, epoch) in batch {
                    worker_epochs.refresh_decoded(&mut previous, &mut decoded);
                    let result = (worker_epochs.for_view(job.key.3) == epoch)
                        .then(|| prepare(&picker, &job, &mut decoded, job.kitty_id));
                    worker_epochs.refresh_decoded(&mut previous, &mut decoded);
                    if result_sender
                        .send(Finished {
                            key: job.key,
                            epoch,
                            result,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
        });
        Self {
            picker: animation_picker,
            animation: Default::default(),
            animation_image: None,
            inline_animations: Default::default(),
            inline_animation_images: std::array::from_fn(|_| None),
            jobs,
            epochs,
            prune_next_frame: false,
            idle_deadline: None,
            finished,
            pending: HashSet::new(),
            failed: HashSet::new(),
            cache: HashMap::new(),
            recent: VecDeque::new(),
            cache_bytes: 0,
            visible: HashSet::new(),
            frame_pinning: false,
            kitty_slots: HashMap::new(),
            is_kitty,
            last_error: None,
            protocol_name,
        }
    }

    pub fn theme_changed(&mut self) {
        if self.picker.protocol_type() == ProtocolType::Halfblocks {
            self.retain_cache(|_, _| false);
            self.animation_image = None;
            self.inline_animation_images.fill_with(|| None);
        }
    }
    pub fn begin_frame(&mut self) {
        self.frame_pinning = true;
        self.visible.clear();
        self.inline_animations.begin_frame();
    }

    pub fn end_frame(&mut self) {
        self.idle_deadline = Some(Instant::now() + Duration::from_secs(60));
        for slot in self.inline_animations.finish_frame() {
            self.inline_animation_images[slot] = None;
        }
        if std::mem::take(&mut self.prune_next_frame) {
            self.prune_hidden();
        } else {
            self.evict_hidden();
        }
    }

    pub fn stop_animation(&mut self) -> bool {
        let was_requested = self.animation.is_requested();
        self.animation.stop();
        self.animation_image = None;
        was_requested
    }

    pub fn stop_inline_animations(&mut self) -> bool {
        let stopped = self.inline_animations.stop_all();
        for slot in &mut self.inline_animation_images {
            *slot = None;
        }
        stopped
    }

    pub fn stop_all_animations(&mut self) -> bool {
        self.stop_animation() | self.stop_inline_animations()
    }

    pub fn poll_animations(&mut self, now: Instant) -> bool {
        self.animation.poll(now) | self.inline_animations.poll(now)
    }

    pub fn animation_deadline(&self) -> Option<Instant> {
        self.animation
            .deadline()
            .into_iter()
            .chain(self.inline_animations.deadline())
            .min()
    }

    pub fn animation_view(&mut self, file: i32, path: &str, size: Size) -> Option<&Protocol> {
        if size.width == 0 || size.height == 0 {
            return None;
        }
        let font = self.picker.font_size();
        let bounds = (
            (u32::from(size.width) * u32::from(font.width).max(1)).min(384),
            (u32::from(size.height) * u32::from(font.height).max(1)).min(288),
        );
        self.animation.request(file, path, bounds);
        let Some(index) = self.animation.frame_index() else {
            self.animation_image = None;
            return None;
        };
        if self
            .animation_image
            .as_ref()
            .is_none_or(|(cached_file, frame, area, _)| {
                *cached_file != file || *frame != index || *area != size
            })
        {
            self.animation_image = None;
            let image = self.animation.image()?;
            let encoded = if self.is_kitty {
                let canvas = Size::new(
                    image.width().div_ceil(u32::from(font.width).max(1)) as u16,
                    image.height().div_ceil(u32::from(font.height).max(1)) as u16,
                );
                let max_width = u32::from(canvas.width) * u32::from(font.width).max(1);
                let max_height = u32::from(canvas.height) * u32::from(font.height).max(1);
                let mut pixels = image::RgbaImage::new(max_width, max_height);
                image::imageops::replace(&mut pixels, &image.into_rgba8(), 0, 0);
                let id = std::process::id().wrapping_shl(8) | 33;
                let tmux = crate::terminal::is_tmux();
                ratatui_image::protocol::kitty::Kitty::new(
                    image::DynamicImage::ImageRgba8(pixels),
                    canvas,
                    id,
                    tmux,
                )
                .map(Protocol::Kitty)
            } else {
                let image = if self.picker.protocol_type() == ProtocolType::Halfblocks {
                    opaque(image)
                } else {
                    image
                };
                self.picker.new_protocol(image, size, Resize::Fit(None))
            };
            self.animation_image = encoded.ok().map(|image| (file, index, size, image));
        }
        self.animation_image.as_ref().map(|(_, _, _, image)| image)
    }

    pub fn inline_animation_view(
        &mut self,
        file: i32,
        path: &str,
        full_size: Size,
    ) -> Option<&SlicedProtocol> {
        if file <= 0 || full_size.width == 0 || full_size.height == 0 {
            return None;
        }
        let font = self.picker.font_size();
        let bounds = (
            (u32::from(full_size.width) * u32::from(font.width).max(1)).min(256),
            (u32::from(full_size.height) * u32::from(font.height).max(1)).min(192),
        );
        if let Some(slot) = self.inline_animations.changed_slot(file, path, bounds) {
            self.inline_animation_images[slot] = None;
        }
        let (slot, index) = self.inline_animations.request(file, path, bounds)?;
        if self.inline_animation_images[slot].as_ref().is_none_or(
            |(cached_file, frame, area, _)| {
                *cached_file != file || *frame != index || *area != full_size
            },
        ) {
            self.inline_animation_images[slot] = None;
            let image = self.inline_animations.image(slot)?;
            let size = fitted_cells(image.width(), image.height(), font, full_size);
            let encoded = if self.picker.protocol_type() == ProtocolType::Halfblocks {
                let pixels = image::DynamicImage::ImageRgba8(crate::resample::crop_canvas(
                    &image,
                    (0, 0, image.width(), image.height()),
                    u32::from(size.width),
                    u32::from(size.height) * 2,
                ));
                ratatui_image::protocol::halfblocks::Halfblocks::new(opaque(pixels), size)
                    .map(SlicedProtocol::Halfblocks)
            } else if self.is_kitty {
                let canvas_width = u32::from(size.width) * u32::from(font.width).max(1);
                let canvas_height = u32::from(size.height) * u32::from(font.height).max(1);
                let pixels = image::DynamicImage::ImageRgba8(crate::resample::crop_canvas(
                    &image,
                    (0, 0, image.width(), image.height()),
                    canvas_width,
                    canvas_height,
                ));
                let id = std::process::id().wrapping_shl(8) | (34 + slot as u32);
                ratatui_image::protocol::kitty::Kitty::new(
                    pixels,
                    size,
                    id,
                    crate::terminal::is_tmux(),
                )
                .map(SlicedProtocol::Kitty)
            } else {
                let canvas_width = u32::from(size.width) * u32::from(font.width).max(1);
                let canvas_height = u32::from(size.height) * u32::from(font.height).max(1);
                let pixels = image::DynamicImage::ImageRgba8(crate::resample::crop_canvas(
                    &image,
                    (0, 0, image.width(), image.height()),
                    canvas_width,
                    canvas_height,
                ));
                SlicedProtocol::new_with_resize(&self.picker, pixels, size, Resize::Crop(None))
            };
            self.inline_animation_images[slot] =
                encoded.ok().map(|image| (file, index, full_size, image));
        }
        self.inline_animation_images[slot]
            .as_ref()
            .map(|(_, _, _, image)| image)
    }

    pub fn close_preview(&mut self) {
        self.stop_animation();
        self.epochs.preview.fetch_add(1, Ordering::Relaxed);
        let _ = self.jobs.try_send(Work::Wake);
        self.failed.retain(|key| !key.3.preview);
        self.visible.retain(|key| !key.3.preview);
        self.retain_cache(|key, _| !key.3.preview);
        self.last_error = None;
    }

    pub fn switch_chat(&mut self) {
        self.stop_all_animations();
        self.epochs.chat.fetch_add(1, Ordering::Relaxed);
        let _ = self.jobs.try_send(Work::Wake);
        self.visible.clear();
        self.failed.clear();
        self.last_error = None;
        self.prune_next_frame = true;
    }

    pub fn prune_idle(&mut self, now: Instant) {
        if self.idle_deadline.is_some_and(|deadline| now >= deadline) {
            self.idle_deadline = None;
            self.prune_hidden();
        }
    }

    fn prune_hidden(&mut self) {
        self.retain_cache(|key, visible| visible.contains(key));
        self.failed.retain(|key| self.visible.contains(key));
        self.failed.shrink_to_fit();
        self.visible.shrink_to_fit();
    }

    fn retain_cache(&mut self, keep: impl Fn(&Key, &HashSet<Key>) -> bool) {
        self.cache.retain(|key, encoded| {
            let keep = keep(key, &self.visible);
            if !keep {
                self.cache_bytes -= encoded.weight();
                self.kitty_slots.remove(key);
            }
            keep
        });
        self.recent.retain(|key| self.cache.contains_key(key));
        self.cache.shrink_to_fit();
        self.recent.shrink_to_fit();
        self.kitty_slots.shrink_to_fit();
    }

    fn evict_hidden(&mut self) {
        while self.cache.len() > 12 || self.cache_bytes > ENCODED_BUDGET {
            let Some(index) = self
                .recent
                .iter()
                .position(|key| !self.visible.contains(key))
            else {
                break;
            };
            let key = self.recent.remove(index).expect("cached key");
            if let Some(old) = self.cache.remove(&key) {
                self.cache_bytes -= old.weight();
            }
            self.kitty_slots.remove(&key);
        }
    }

    pub fn request(&mut self, file_id: i32, path: &str, area: Size) {
        self.request_view(file_id, path, area, View::default());
    }
    pub fn request_view(&mut self, file_id: i32, path: &str, area: Size, view: View) {
        if file_id == 0 || area.width == 0 || area.height == 0 {
            return;
        }
        let key = (file_id, area.width, area.height, view);
        if self.frame_pinning {
            self.visible.insert(key);
        }
        if self.cache.contains_key(&key) {
            self.recent.retain(|candidate| *candidate != key);
            self.recent.push_back(key);
            return;
        }
        if self.pending.contains(&key) || self.failed.contains(&key) {
            return;
        }
        // A cached or pending frame owns its ID until eviction/cancellation.
        // Counting successful encodes cannot establish whether an old ID is free.
        let kitty_id = if self.is_kitty {
            let prefix = std::process::id().wrapping_shl(8);
            let Some(id) = (1..=32)
                .map(|slot| prefix | slot)
                .find(|id| !self.kitty_slots.values().any(|used| used == id))
            else {
                return;
            };
            id
        } else {
            0
        };
        let job = Job {
            key,
            path: path.to_owned(),
            kitty_id,
        };
        match self
            .jobs
            .try_send(Work::Prepare(job, self.epochs.for_view(view)))
        {
            Ok(()) => {
                self.pending.insert(key);
                if self.is_kitty {
                    self.kitty_slots.insert(key, kitty_id);
                }
            }
            Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => {
                self.last_error = Some("图片处理线程已停止".into());
            }
        }
    }

    pub fn request_inline(&mut self, file_id: i32, path: &str, full_size: Size) {
        self.request_view(
            file_id,
            path,
            full_size,
            View {
                inline: true,
                ..View::default()
            },
        );
    }
    pub fn get_inline(&self, file_id: i32, full_size: Size) -> Option<&SlicedProtocol> {
        self.cache
            .get(&(
                file_id,
                full_size.width,
                full_size.height,
                View {
                    inline: true,
                    ..View::default()
                },
            ))
            .and_then(Encoded::inline)
    }

    pub fn inline_failed(&self, file_id: i32, size: Size) -> bool {
        self.failed.contains(&(
            file_id,
            size.width,
            size.height,
            View {
                inline: true,
                ..View::default()
            },
        ))
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(finished) = self.finished.try_recv() {
            self.pending.remove(&finished.key);
            let visible = self.visible.contains(&finished.key);
            if finished.epoch != self.epochs.for_view(finished.key.3)
                || (!visible && self.frame_pinning && self.idle_deadline.is_none())
            {
                self.kitty_slots.remove(&finished.key);
                changed |= visible;
                continue;
            }
            match finished.result {
                Some(Ok(protocol)) => {
                    self.cache_bytes += protocol.weight();
                    if let Some(old) = self.cache.insert(finished.key, protocol) {
                        self.cache_bytes -= old.weight();
                    }
                    self.recent.retain(|key| *key != finished.key);
                    self.recent.push_back(finished.key);
                    self.evict_hidden();
                    self.last_error = None;
                }
                Some(Err(error)) => {
                    self.kitty_slots.remove(&finished.key);
                    if self.failed.len() >= 64
                        && let Some(old) = self.failed.iter().next().copied()
                    {
                        self.failed.remove(&old);
                    }
                    self.failed.insert(finished.key);
                    self.last_error = Some(error);
                }
                None => {
                    self.kitty_slots.remove(&finished.key);
                    continue;
                }
            }
            changed = true;
        }
        changed
    }

    pub fn get(&self, file_id: i32, area: Size) -> Option<&Protocol> {
        self.cache
            .get(&(file_id, area.width, area.height, View::default()))
            .and_then(Encoded::regular)
    }
    pub fn get_view(&mut self, file_id: i32, area: Size, view: View) -> Option<&Protocol> {
        let requested = (file_id, area.width, area.height, view);
        let key = if self.cache.contains_key(&requested) {
            Some(requested)
        } else {
            self.recent
                .iter()
                .rev()
                .find(|key| {
                    key.0 == file_id
                        && key.1 == area.width
                        && key.2 == area.height
                        && !key.3.inline
                        && key.3.preview == view.preview
                })
                .copied()
        }?;
        if self.frame_pinning {
            self.visible.insert(key);
        }
        self.cache.get(&key).and_then(Encoded::regular)
    }
}

fn prepare(
    picker: &Picker,
    job: &Job,
    decoded: &mut Decoded,
    kitty_id: u32,
) -> Result<Encoded, String> {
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
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(64 * 1024 * 1024);
        limits.max_image_width = Some(SOURCE_EDGE);
        limits.max_image_height = Some(SOURCE_EDGE);
        let mut reader = image::ImageReader::open(&job.path)
            .map_err(|error| error.to_string())?
            .with_guessed_format()
            .map_err(|error| error.to_string())?;
        reader.limits(limits.clone());
        let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
        let (width, height) = decoder.dimensions();
        if width > SOURCE_EDGE
            || height > SOURCE_EDGE
            || u64::from(width) * u64::from(height) > 16_000_000
        {
            return Err("图片像素过大，请用外部程序打开".into());
        }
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
        let (image, cropped_view) = if picker.protocol_type() == ProtocolType::Halfblocks {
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
        } else if u64::from(image.width()) * u64::from(image.height()) * 4 <= DECODED_BUDGET as u64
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
    let cached = decoded.back().expect("decoded");
    let image = &cached.image;
    let view = job.key.3;
    let (x, y, width, height) = crop_region(
        image.width(),
        image.height(),
        if cached.cropped_view.is_some() {
            View::default()
        } else {
            view
        },
    );
    let region = (x, y, width, height);
    let mut size = Size::new(job.key.1.min(160), job.key.2.min(60));
    if picker.protocol_type() == ProtocolType::Halfblocks {
        let size = fitted_cells(width, height, picker.font_size(), size);
        // Encode at the two pixels per cell actually visible in the fallback.
        // Avoid allocating a full terminal-font-sized intermediate bitmap.
        let pixels = image::DynamicImage::ImageRgba8(crate::resample::crop_canvas(
            image,
            region,
            u32::from(size.width),
            u32::from(size.height) * 2,
        ));
        let halfblocks = ratatui_image::protocol::halfblocks::Halfblocks::new(opaque(pixels), size)
            .map_err(|error| error.to_string())?;
        let bytes = usize::from(size.width)
            * usize::from(size.height)
            * std::mem::size_of::<ratatui_image::protocol::halfblocks::HalfBlock>();
        return Ok(if view.inline {
            Encoded::Inline(SlicedProtocol::Halfblocks(halfblocks), bytes)
        } else {
            Encoded::Regular(Protocol::Halfblocks(halfblocks), bytes)
        });
    }
    // Inline images stay small; the detailed viewer gets a larger pixel canvas.
    let font = picker.font_size();
    if font.width > 1024 || font.height > 1024 {
        return Err("终端报告的字体尺寸过大，请使用字符预览或外部程序打开".into());
    }
    let edge = if view.inline { 960 } else { 2048 };
    size.width = size.width.min((edge / font.width.max(1)).max(1));
    size.height = size.height.min((edge / font.height.max(1)).max(1));
    let pixels = u64::from(size.width)
        * u64::from(size.height)
        * u64::from(font.width)
        * u64::from(font.height);
    if pixels > NATIVE_PIXELS {
        let ratio = (NATIVE_PIXELS as f64 / pixels as f64).sqrt();
        size.width = ((f64::from(size.width) * ratio) as u16).max(1);
        size.height = ((f64::from(size.height) * ratio) as u16).max(1);
    }
    size = fitted_cells(width, height, font, size);
    let canvas_width = u32::from(size.width) * u32::from(font.width);
    let canvas_height = u32::from(size.height) * u32::from(font.height);
    // Count the fitted canvas, rather than unused space in the available area.
    let bytes = canvas_width as usize
        * canvas_height as usize
        * if picker.protocol_type() == ProtocolType::Kitty {
            6
        } else {
            12
        };
    let pixels = image::DynamicImage::ImageRgba8(crate::resample::crop_canvas(
        image,
        region,
        canvas_width,
        canvas_height,
    ));
    if picker.protocol_type() == ProtocolType::Kitty {
        ratatui_image::protocol::kitty::Kitty::new(
            pixels,
            size,
            kitty_id,
            crate::terminal::is_tmux(),
        )
        .map(|image| {
            if view.inline {
                Encoded::Inline(SlicedProtocol::Kitty(image), bytes)
            } else {
                Encoded::Regular(Protocol::Kitty(image), bytes)
            }
        })
        .map_err(|e| e.to_string())
    } else if view.inline {
        // Already fitted and padded: protocol constructors must not resample.
        SlicedProtocol::new_with_resize(picker, pixels, size, Resize::Crop(None))
            .map(|protocol| Encoded::Inline(protocol, bytes))
            .map_err(|error| error.to_string())
    } else {
        picker
            .new_protocol(pixels, size, Resize::Fit(None))
            .map(|protocol| Encoded::Regular(protocol, bytes))
            .map_err(|error| error.to_string())
    }
}

fn opaque(image: image::DynamicImage) -> image::DynamicImage {
    let mut rgba = image.into_rgba8();
    let background = crate::theme::background_rgb();
    for pixel in rgba.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for (channel, bg) in pixel.0.iter_mut().zip(background) {
            *channel =
                ((u16::from(*channel) * alpha + u16::from(bg) * (255 - alpha) + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
    image::DynamicImage::ImageRgba8(rgba)
}

fn reserve_decoded(decoded: &mut Decoded, incoming: usize) {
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

fn fitted_cells(width: u32, height: u32, font: ratatui_image::FontSize, available: Size) -> Size {
    let (width, height) = crate::resample::fit(
        width,
        height,
        u32::from(available.width) * u32::from(font.width),
        u32::from(available.height) * u32::from(font.height),
    );
    Size::new(
        width.div_ceil(u32::from(font.width)) as u16,
        height.div_ceil(u32::from(font.height)) as u16,
    )
}

fn crop_region(width: u32, height: u32, view: View) -> (u32, u32, u32, u32) {
    let crop_width = (width * 100 / u32::from(view.zoom.clamp(100, 400))).max(1);
    let crop_height = (height * 100 / u32::from(view.zoom.clamp(100, 400))).max(1);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    // Large debug-mode encodes can starve each other's worker deadlines
    // when libtest runs every high-DPI and large-source fixture in parallel.
    static LARGE_IMAGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn preview_uses_rotated_jpeg_dimensions() {
        let input = crate::attachments::rotated_fixture();
        let mut decoded = Decoded::new();
        let job = Job {
            key: (1, 10, 10, View::default()),
            path: input.path.display().to_string(),
            kitty_id: 0,
        };
        prepare(&Picker::halfblocks(), &job, &mut decoded, 0).unwrap();
        let image = &decoded.back().unwrap().image;
        assert_eq!((image.width(), image.height()), (4, 8));
    }
    #[test]
    fn closing_preview_and_switching_chats_release_cache_without_evicting_visible_frames() {
        let path =
            std::env::temp_dir().join(format!("teleaf-lifecycle-{}.png", std::process::id()));
        image::RgbImage::from_pixel(24, 16, image::Rgb([20, 60, 100]))
            .save(&path)
            .unwrap();
        let path_str = path.to_str().unwrap();
        let size = Size::new(10, 7);
        let inline = View {
            inline: true,
            ..View::default()
        };
        let preview = View {
            preview: true,
            ..View::default()
        };
        let mut manager = MediaManager::from_picker(Picker::halfblocks());
        let await_jobs = |manager: &mut MediaManager| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !manager.pending.is_empty() && Instant::now() < deadline {
                manager.poll();
                thread::sleep(Duration::from_millis(2));
            }
            assert!(manager.pending.is_empty());
        };

        manager.begin_frame();
        manager.request_inline(1, path_str, size);
        manager.request_view(9, path_str, size, preview);
        manager.end_frame();
        await_jobs(&mut manager);
        assert!(manager.cache.contains_key(&(9, 10, 7, preview)));
        manager.request_view(10, path_str, size, preview);
        manager.close_preview();
        await_jobs(&mut manager);
        assert!(!manager.cache.keys().any(|key| key.3.preview));
        assert!(manager.get_inline(1, size).is_some());

        manager.request_inline(2, path_str, size);
        await_jobs(&mut manager);
        manager.switch_chat();
        manager.begin_frame();
        manager.request_inline(2, path_str, size);
        manager.end_frame();
        assert_eq!(
            manager.cache.keys().copied().collect::<Vec<_>>(),
            [(2, 10, 7, inline)]
        );

        manager.begin_frame();
        manager.request_inline(1, path_str, size);
        manager.request_inline(2, path_str, size);
        manager.end_frame();
        await_jobs(&mut manager);
        manager.begin_frame();
        manager.request_inline(2, path_str, size);
        manager.end_frame();
        let idle = manager.idle_deadline.unwrap();
        manager.prune_idle(idle - Duration::from_millis(1));
        assert_eq!(manager.cache.len(), 2);
        manager.prune_idle(idle);
        assert!(manager.idle_deadline.is_none());
        assert_eq!(
            manager.cache.keys().copied().collect::<Vec<_>>(),
            [(2, 10, 7, inline)]
        );
        assert!(!manager.poll());

        let mut decoded = Decoded::new();
        for (file_id, view) in [(1, inline), (9, preview)] {
            let job = Job {
                key: (file_id, 10, 7, view),
                path: path_str.into(),
                kitty_id: 0,
            };
            prepare(&Picker::halfblocks(), &job, &mut decoded, 0).unwrap();
        }
        assert!(
            decoded
                .iter()
                .all(|source| source.image.as_rgb8().is_some())
        );
        let mut epochs = manager.epochs.for_view(preview);
        manager.close_preview();
        manager.epochs.refresh_decoded(&mut epochs, &mut decoded);
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].file_id, 1);
        manager.switch_chat();
        manager.epochs.refresh_decoded(&mut epochs, &mut decoded);
        assert!(decoded.is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn sixel_encodes_inline_and_detail_with_bounded_canvas() {
        let path = std::env::temp_dir().join(format!("teleaf-sixel-{}.png", std::process::id()));
        image::RgbImage::from_fn(64, 32, |x, y| image::Rgb([x as u8 * 3, y as u8 * 5, 90]))
            .save(&path)
            .unwrap();
        #[allow(deprecated)]
        let mut picker = Picker::from_fontsize(ratatui_image::FontSize::new(12, 24));
        picker.set_protocol_type(ProtocolType::Sixel);
        for inline in [false, true] {
            let job = Job {
                key: (
                    1,
                    8,
                    4,
                    View {
                        inline,
                        ..View::default()
                    },
                ),
                path: path.to_string_lossy().into_owned(),
                kitty_id: 1,
            };
            let encoded = prepare(&picker, &job, &mut Decoded::new(), 1).unwrap();
            assert!(encoded.weight() <= ENCODED_BUDGET);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(8, 4)).unwrap();
            terminal
                .draw(|frame| {
                    if let Some(protocol) = encoded.inline() {
                        frame.render_widget(
                            ratatui_image::sliced::SlicedImage::new(
                                protocol,
                                ratatui_image::sliced::SignedPosition::from((0, 0)),
                            ),
                            frame.area(),
                        );
                    } else {
                        frame.render_widget(
                            ratatui_image::Image::new(encoded.regular().unwrap()),
                            frame.area(),
                        );
                    }
                })
                .unwrap();
            let payload = terminal.backend().buffer()[(0, 0)].symbol();
            assert!(payload.contains("\x1bP") && payload.contains("\x1b\\"));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn extreme_aspect_ratio_is_rejected_before_allocating_resampler_scratch() {
        let path = std::env::temp_dir().join(format!("tg-wide-source-{}.png", std::process::id()));
        image::RgbImage::from_pixel(SOURCE_EDGE + 1, 1, image::Rgb([20, 30, 40]))
            .save(&path)
            .unwrap();
        let job = Job {
            key: (1, 8, 8, View::default()),
            path: path.to_string_lossy().into_owned(),
            kitty_id: 1,
        };
        let mut decoded = Decoded::new();
        assert!(prepare(&Picker::halfblocks(), &job, &mut decoded, 1).is_err());
        assert!(decoded.is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn visible_images_survive_budget_pressure_and_settle_without_reload_loops() {
        let _guard = LARGE_IMAGE.lock().unwrap_or_else(|err| err.into_inner());
        let path = std::env::temp_dir().join(format!("tg-pinned-{}.png", std::process::id()));
        image::RgbImage::from_pixel(16, 16, image::Rgb([200, 100, 30]))
            .save(&path)
            .unwrap();
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Kitty);
        let mut manager = MediaManager::from_picker(picker);
        let size = Size::new(160, 60);
        let deadline = std::time::Instant::now() + Duration::from_secs(6);
        loop {
            manager.poll();
            manager.begin_frame();
            for id in 1..=3 {
                manager.request(id, path.to_str().unwrap(), size);
            }
            manager.end_frame();
            if (1..=3).all(|id| manager.get(id, size).is_some()) && manager.pending.is_empty() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "visible images keep reloading under budget pressure"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            manager.cache_bytes > ENCODED_BUDGET,
            "fixture must exercise working-set pressure"
        );
        for _ in 0..30 {
            assert!(!manager.poll());
            manager.begin_frame();
            for id in 1..=3 {
                manager.request(id, path.to_str().unwrap(), size);
                assert!(manager.get(id, size).is_some());
            }
            manager.end_frame();
            assert!(manager.pending.is_empty());
        }
        manager.begin_frame();
        manager.request(3, path.to_str().unwrap(), size);
        manager.end_frame();
        assert!(
            manager.cache_bytes <= ENCODED_BUDGET,
            "hidden images should be reclaimed"
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_hot_kitty_frame_keeps_its_id_while_many_other_frames_are_encoded() {
        let path = std::env::temp_dir().join(format!("tg-held-id-{}.png", std::process::id()));
        image::RgbImage::from_pixel(16, 16, image::Rgb([200, 100, 30]))
            .save(&path)
            .unwrap();
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Kitty);
        let mut manager = MediaManager::from_picker(picker);
        let size = Size::new(8, 8);
        let held = (1, 8, 8, View::default());
        for id in 1..=70 {
            manager.request(1, path.to_str().unwrap(), size);
            manager.request(id, path.to_str().unwrap(), size);
            let key = (id, 8, 8, View::default());
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while !manager.cache.contains_key(&key) {
                manager.poll();
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(
                manager.kitty_slots.get(&held),
                Some(&(std::process::id().wrapping_shl(8) | 1))
            );
            let ids: HashSet<_> = manager.kitty_slots.values().collect();
            assert_eq!(
                ids.len(),
                manager.kitty_slots.len(),
                "a live image ID was overwritten"
            );
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn large_native_zoom_crops_original_before_downsampling_and_bounds_decoded_bytes() {
        let _guard = LARGE_IMAGE.lock().unwrap_or_else(|err| err.into_inner());
        let path = std::env::temp_dir().join(format!("tg-zoom-detail-{}.png", std::process::id()));
        image::RgbImage::from_pixel(2048, 2048, image::Rgb([200, 100, 30]))
            .save(&path)
            .unwrap();
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Kitty);
        let view = View {
            zoom: 400,
            ..View::default()
        };
        let job = Job {
            key: (1, 16, 8, view),
            path: path.to_string_lossy().into_owned(),
            kitty_id: 1,
        };
        let mut decoded = Decoded::new();
        prepare(&picker, &job, &mut decoded, 1).unwrap();
        assert_eq!(decoded[0].cropped_view, Some(view));
        assert_eq!(
            (decoded[0].image.width(), decoded[0].image.height()),
            (512, 512),
            "4x zoom must use the original 512px crop, not a shrunken-source 256px crop"
        );
        assert!(
            decoded
                .iter()
                .map(|image| image.image.as_bytes().len())
                .sum::<usize>()
                <= DECODED_BUDGET
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn native_cache_evicts_by_memory_budget_and_caps_large_font_canvas() {
        let _guard = LARGE_IMAGE.lock().unwrap_or_else(|err| err.into_inner());
        let path =
            std::env::temp_dir().join(format!("tg-native-budget-{}.png", std::process::id()));
        image::RgbImage::from_fn(96, 96, |x, y| image::Rgb([x as u8, y as u8, 50]))
            .save(&path)
            .unwrap();
        // Fixture-only constructor: emulate high DPI without querying the user's terminal.
        #[allow(deprecated)]
        let mut picker = Picker::from_fontsize(ratatui_image::FontSize::new(40, 80));
        picker.set_protocol_type(ProtocolType::Kitty);
        let mut manager = MediaManager::from_picker(picker);
        for index in 0..4 {
            let view = View {
                zoom: 200,
                x: index * 200,
                ..View::default()
            };
            let size = Size::new(160, 60);
            let key = (55, size.width, size.height, view);
            manager.request_view(55, path.to_str().unwrap(), size, view);
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            while !manager.cache.contains_key(&key) {
                manager.poll();
                assert!(
                    std::time::Instant::now() < deadline,
                    "bounded canvas failed to settle"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            let encoded = manager.cache.get(&key).unwrap();
            let size = encoded.regular().unwrap().size();
            assert!(u32::from(size.width) * 40 <= 2048);
            assert!(u32::from(size.height) * 80 <= 2048);
            assert!(u64::from(size.width) * 40 * u64::from(size.height) * 80 <= NATIVE_PIXELS);
            assert!(manager.cache_bytes <= ENCODED_BUDGET);
        }
        assert!(
            manager.cache.len() < 4,
            "byte budget must evict before the item limit"
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn decoded_cache_reduces_large_16_bit_images_to_bounded_rgba8() {
        let _guard = LARGE_IMAGE.lock().unwrap_or_else(|err| err.into_inner());
        let path =
            std::env::temp_dir().join(format!("tg-decode-budget-{}.png", std::process::id()));
        image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_pixel(
            1024,
            1024,
            image::Rgba([65535, 20000, 10000, 65535]),
        )
        .save(&path)
        .unwrap();
        let mut decoded = Decoded::new();
        let job = Job {
            kitty_id: 1,
            key: (51, 160, 60, View::default()),
            path: path.to_string_lossy().into_owned(),
        };
        let encoded = prepare(&Picker::halfblocks(), &job, &mut decoded, 1).unwrap();
        let image = &decoded[0].image;
        assert_eq!(image.color(), image::ColorType::Rgba8);
        assert!(image.width() <= 768 && image.height() <= 768);
        assert!(image.as_bytes().len() <= 768 * 768 * 4);
        assert!(
            encoded.weight() < 256 * 1024,
            "fallback should cache cells, not font-sized pixels"
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn halfblock_fallback_can_decode_png() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("tg-tui-media-{}-{nonce}.png", std::process::id()));
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([240, 80, 40, 255]));
        image.save(&path).expect("write image fixture");
        let job = Job {
            kitty_id: 1,
            key: (1, 4, 4, View::default()),
            path: path.to_string_lossy().into_owned(),
        };
        let result = prepare(&Picker::halfblocks(), &job, &mut Decoded::new(), 1);
        let _ = fs::remove_file(&path);
        if let Err(error) = result {
            panic!("halfblock preview failed: {error}");
        }
    }
    #[test]
    fn zoom_crops_reuse_decoded_image_after_source_is_removed() {
        let path = std::env::temp_dir().join(format!("tg-zoom-cache-{}.png", std::process::id()));
        let image = image::RgbImage::from_fn(32, 32, |x, y| {
            image::Rgb([(x * 7) as u8, (y * 7) as u8, 50])
        });
        image.save(&path).unwrap();
        let mut decoded = Decoded::new();
        let mut job = Job {
            kitty_id: 1,
            key: (999, 8, 8, View::default()),
            path: path.to_string_lossy().into_owned(),
        };
        let first = prepare(&Picker::halfblocks(), &job, &mut decoded, 1).unwrap();
        let first = first.regular().unwrap();
        std::fs::remove_file(&path).unwrap();
        job.key.3 = View {
            zoom: 300,
            x: 0,
            y: 1000,
            ..View::default()
        };
        let second = prepare(&Picker::halfblocks(), &job, &mut decoded, 1).unwrap();
        let second = second.regular().unwrap();
        let render = |protocol: &Protocol| {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(8, 8)).unwrap();
            terminal
                .draw(|frame| {
                    frame.render_widget(ratatui_image::Image::new(protocol), frame.area())
                })
                .unwrap();
            terminal.backend().buffer().clone()
        };
        assert_eq!(
            first.size(),
            second.size(),
            "zoom must magnify content without shrinking its display area"
        );
        assert_ne!(render(first), render(second));
        assert_eq!(decoded.len(), 1);
    }
    #[test]
    fn inline_scroll_clips_pixels_without_rescaling_or_reencoding() {
        use ratatui_image::sliced::{SignedPosition, SlicedImage};
        let path = std::env::temp_dir().join(format!("tg-inline-{}.png", std::process::id()));
        image::RgbImage::from_fn(32, 64, |x, y| image::Rgb([x as u8 * 7, y as u8 * 3, 60]))
            .save(&path)
            .unwrap();
        let job = Job {
            kitty_id: 1,
            key: (
                44,
                8,
                8,
                View {
                    inline: true,
                    ..View::default()
                },
            ),
            path: path.to_string_lossy().into_owned(),
        };
        let prepared = prepare(&Picker::halfblocks(), &job, &mut Decoded::new(), 1).unwrap();
        let full = prepared.inline().unwrap();
        let render = |top: i16, height: u16| {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(8, height)).unwrap();
            terminal
                .draw(|frame| {
                    frame.render_widget(
                        SlicedImage::new(full, SignedPosition::from((0, -top))),
                        frame.area(),
                    )
                })
                .unwrap();
            terminal.backend().buffer().clone()
        };
        let full = render(0, 8);
        let clipped = render(2, 3);
        for y in 0..3 {
            for x in 0..8 {
                assert_eq!(full[(x, y + 2)], clipped[(x, y)]);
            }
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn rapid_zoom_requests_settle_on_final_view_with_bounded_cache_and_no_pending_leaks() {
        let path = std::env::temp_dir().join(format!("tg-zoom-queue-{}.png", std::process::id()));
        image::RgbImage::from_fn(64, 64, |x, y| image::Rgb([x as u8, y as u8, 0]))
            .save(&path)
            .unwrap();
        let mut manager = MediaManager::from_picker(Picker::halfblocks());
        let size = Size::new(12, 8);
        let final_view = View {
            zoom: 400,
            x: 999,
            y: 0,
            ..View::default()
        };
        for x in 0..100 {
            manager.request_view(
                91,
                path.to_str().unwrap(),
                size,
                View {
                    zoom: 200,
                    x: x * 10,
                    y: 500,
                    ..View::default()
                },
            );
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            manager.poll();
            manager.request_view(91, path.to_str().unwrap(), size, final_view);
            if manager.pending.is_empty() && manager.cache.contains_key(&(91, 12, 8, final_view)) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "zoom pipeline did not settle"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(manager.cache.len() <= 12);
        assert!(manager.recent.len() <= 12);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn kitty_zoom_reuses_bounded_terminal_ids_without_colliding_with_cached_frames() {
        let path = std::env::temp_dir().join(format!("tg-kitty-zoom-{}.png", std::process::id()));
        image::RgbImage::from_pixel(16, 16, image::Rgb([200, 100, 30]))
            .save(&path)
            .unwrap();
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Kitty);
        let mut manager = MediaManager::from_picker(picker);
        let mut ids = HashSet::new();
        for index in 0..40 {
            let view = View {
                zoom: 200,
                x: index * 20,
                y: 500,
                ..View::default()
            };
            let key = (77, 8, 8, view);
            manager.request_view(77, path.to_str().unwrap(), Size::new(8, 8), view);
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while !manager.cache.contains_key(&key) {
                manager.poll();
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(8, 8)).unwrap();
            terminal
                .draw(|frame| {
                    frame.render_widget(
                        ratatui_image::Image::new(
                            manager.cache.get(&key).unwrap().regular().unwrap(),
                        ),
                        frame.area(),
                    )
                })
                .unwrap();
            let symbols = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            let start = symbols.find("i=").expect("Kitty upload ID") + 2;
            let id = symbols[start..]
                .split(',')
                .next()
                .unwrap()
                .parse::<u32>()
                .unwrap();
            ids.insert(id);
            assert!(manager.cache.len() <= 12);
        }
        assert!(ids.len() <= 32);
        std::fs::remove_file(path).unwrap();
    }
}
