//! One local animation preview at a time. Decoding and process waits stay off the UI thread.
mod tgs;
mod webm;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, RgbaImage, codecs::gif::GifDecoder};
use std::{
    fs::File,
    io::{BufReader, Read, Seek},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
#[cfg(all(
    feature = "terminal-ffmpeg",
    not(any(target_os = "ios", target_os = "android"))
))]
mod terminal;
#[cfg(any(test, feature = "test-support"))]
pub use tgs::tgs_fixture;

const FRAME_BUDGET: usize = 8 * 1024 * 1024;
const MAX_FRAMES: usize = 60;
pub const MAX_INLINE_SLOTS: usize = 4;
/// NSH desktops provide Media Foundation, AVPlayer or GTK media surfaces.
pub const SYSTEM_VIDEO: bool = cfg!(any(windows, target_os = "macos", target_os = "linux"));
const INLINE_SLOT_BUDGET: usize = 2 * 1024 * 1024;
const INLINE_MAX_FRAMES: usize = 36;
// Bound cold starts separately: a stream retains its worker after frame 1,
// so treating it as a pending decode would starve slots three and four.
const MAX_INLINE_STARTS: usize = 2;
const DECODE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
struct Target {
    file: i32,
    path: PathBuf,
    bounds: (u32, u32),
    budget: usize,
    max_frames: usize,
}

struct Frame {
    rgba: Arc<Vec<u8>>,
    duration: Duration,
}

/// NSH can retain a frame while uploading it without copying the whole
/// bitmap on the UI thread or keeping the rest of a chunk alive.
#[derive(Clone)]
pub struct SharedPixels(Arc<Vec<u8>>);
impl AsRef<[u8]> for SharedPixels {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

struct Frames {
    size: (u32, u32),
    frames: Vec<Frame>,
    more: bool,
}

// Cargo can unify the terminal feature in a workspace build. Still choose the
// backend per host, before even looking up a program on PATH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoBackend {
    Native,
    Terminal,
}

impl VideoBackend {
    pub(crate) fn auto_download(self, size: u64, builtin: bool) -> bool {
        builtin
            || match self {
                Self::Native => SYSTEM_VIDEO && size > 0,
                Self::Terminal => has_ffmpeg(),
            }
    }
}

#[derive(Clone, Copy, Debug)]
enum DecodeStop {
    Failed(&'static str),
    NativeVideo,
}

struct Job {
    target: Target,
    cancel: Arc<AtomicBool>,
    notify: Arc<AtomicBool>,
    result: Receiver<Result<Frames, DecodeStop>>,
}

struct RunningGuard {
    active: Arc<AtomicBool>,
    wake: Option<Arc<dyn crate::host::WakeHandle>>,
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        if let Some(wake) = &self.wake {
            wake.wake();
        }
    }
}

pub struct Player {
    backend: VideoBackend,
    wake: Option<Arc<dyn crate::host::WakeHandle>>,
    budget: usize,
    max_frames: usize,
    target: Option<Target>,
    job: Option<Job>,
    running: Option<Arc<AtomicBool>>,
    frames: Option<Frames>,
    stopped: Option<DecodeStop>,
    frame: usize,
    serial: usize,
    waiting: bool,
    next: Option<Instant>,
}

impl Default for Player {
    fn default() -> Self {
        Self::with_limits(FRAME_BUDGET, MAX_FRAMES)
    }
}

impl Player {
    pub fn native_with_waker(wake: Arc<dyn crate::host::WakeHandle>) -> Self {
        let mut player = Self::default();
        player.backend = VideoBackend::Native;
        player.wake = Some(wake);
        player
    }
    pub fn terminal_with_waker(wake: Arc<dyn crate::host::WakeHandle>) -> Self {
        let mut player = Self::default();
        player.backend = VideoBackend::Terminal;
        player.wake = Some(wake);
        player
    }
    pub fn with_limits(budget: usize, max_frames: usize) -> Self {
        Self {
            budget,
            max_frames,
            backend: VideoBackend::Terminal,
            wake: None,
            target: None,
            job: None,
            running: None,
            frames: None,
            stopped: None,
            frame: 0,
            serial: 0,
            waiting: false,
            next: None,
        }
    }

    fn is_running(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|active| active.load(Ordering::Acquire))
    }

    pub fn request(&mut self, file: i32, path: &str, bounds: (u32, u32)) {
        self.request_with_spawn(file, path, bounds, true);
    }

    fn request_with_spawn(&mut self, file: i32, path: &str, bounds: (u32, u32), allow_spawn: bool) {
        if bounds.0 == 0 || bounds.1 == 0 {
            self.stop();
            self.stopped = Some(DecodeStop::Failed("动图尺寸无效"));
            return;
        }
        if self
            .target
            .as_ref()
            .is_some_and(|t| t.file == file && t.bounds == bounds && t.path == Path::new(path))
        {
            if allow_spawn && self.frames.is_none() && self.stopped.is_none() {
                self.start();
            }
            return;
        }
        self.stop();
        self.target = Some(Target {
            file,
            path: path.into(),
            bounds,
            budget: self.budget,
            max_frames: self.max_frames,
        });
        if allow_spawn {
            self.start();
        }
    }

    fn needs_start(&self) -> bool {
        self.target.is_some()
            && self.job.is_none()
            && !self.is_running()
            && self.frames.is_none()
            && self.stopped.is_none()
    }

    fn starting(&self) -> bool {
        self.frames.is_none() && (self.job.is_some() || self.is_running())
    }

    pub(crate) fn playing(&self) -> bool {
        self.next.is_some()
    }

    fn start(&mut self) {
        if self.job.is_some() || self.is_running() {
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        let worker_target = target.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (send, result) = mpsc::sync_channel(1);
        let notify = Arc::new(AtomicBool::new(true));
        let running = Arc::new(AtomicBool::new(true));
        let guard_running = Arc::clone(&running);
        self.running = Some(running);
        self.job = Some(Job {
            target,
            cancel,
            notify: notify.clone(),
            result,
        });
        let wake = self.wake.clone();
        let guard_wake = wake.clone();
        let backend = self.backend;
        thread::spawn(move || {
            let _guard = RunningGuard {
                active: guard_running,
                wake: guard_wake,
            };
            let signal = || {
                if let Some(wake) = &wake
                    && notify.swap(false, Ordering::AcqRel)
                {
                    wake.wake();
                }
            };
            let publish = |frames| {
                send.send(Ok(frames)).map_err(|_| "动图已关闭")?;
                signal();
                Ok(())
            };
            let decoded =
                decode_for_player(backend, &worker_target, &worker_cancel, Some(&publish));
            if send.send(decoded).is_ok() {
                signal();
            }
        });
    }

    pub fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            job.notify.store(true, Ordering::Release);
            // Dropping the receiver immediately closes the channel so a cold-starting
            // or streaming worker discards its RGBA chunk and exits instead of blocking.
        }
        self.target = None;
        self.frames = None;
        self.stopped = None;
        self.frame = 0;
        self.serial = 0;
        self.waiting = false;
        self.next = None;
    }

    pub fn is_requested(&self) -> bool {
        self.target.is_some()
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        self.poll_with_spawn(now, true)
    }

    fn poll_with_spawn(&mut self, now: Instant, allow_spawn: bool) -> bool {
        let mut changed = false;
        // Use the preceding deadline, not the eventual UI wake time. Drop
        // overdue frames rather than accumulating timer jitter indefinitely.
        for _ in 0..5 {
            let mut at = now;
            if let Some(frames) = &self.frames {
                let Some(next) = self.next.filter(|next| *next <= now) else {
                    return changed;
                };
                at = next;
                if self.frame + 1 < frames.frames.len() || !frames.more {
                    self.frame = (self.frame + 1) % frames.frames.len();
                    self.serial = self.serial.wrapping_add(1);
                    self.next = Some(at + frames.frames[self.frame].duration);
                    changed = true;
                    continue;
                }
            }
            let Some(job) = self.job.as_ref() else {
                if allow_spawn && self.needs_start() {
                    self.start();
                }
                return changed;
            };
            // Only arm a wake when the queue has run dry. Recheck after
            // arming to cover a producer publishing between read and sleep.
            let mut ready = job.result.try_recv();
            if matches!(ready, Err(TryRecvError::Empty)) {
                job.notify.store(true, Ordering::Release);
                ready = job.result.try_recv();
            }
            let result = match ready {
                Ok(r) => r,
                Err(TryRecvError::Disconnected) => Err(DecodeStop::Failed("动图解码已中断")),
                Err(TryRecvError::Empty) => {
                    self.waiting = self.wake.is_some();
                    if self.next.is_some() && !self.waiting {
                        self.next = Some(now + Duration::from_millis(16));
                    }
                    return changed;
                }
            };
            job.notify.store(false, Ordering::Release);
            if self.waiting {
                at = now;
                self.waiting = false;
            }
            if job.cancel.load(Ordering::Relaxed) || self.target.as_ref() != Some(&job.target) {
                self.job = None;
                if allow_spawn {
                    self.start();
                }
                return changed;
            }
            match result {
                Ok(frames) => {
                    if !frames.more {
                        self.job = None;
                    }
                    self.next = (frames.more || frames.frames.len() > 1)
                        .then(|| at + frames.frames[0].duration);
                    if self.frames.is_some() {
                        self.serial = self.serial.wrapping_add(1);
                    }
                    self.frame = 0;
                    self.frames = Some(frames);
                    changed = true;
                }
                Err(error) => {
                    self.job = None;
                    self.next = None;
                    self.frames = None;
                    self.stopped = Some(error);
                    return true;
                }
            }
        }
        if self.next.is_some_and(|n| n <= now)
            && let Some(frames) = &self.frames
        {
            self.next = Some(now + frames.frames[self.frame].duration);
        }
        changed
    }

    pub fn toggle(&mut self, now: Instant) -> bool {
        if let Some(frames) = self
            .frames
            .as_ref()
            .filter(|frames| frames.more || frames.frames.len() > 1)
        {
            self.waiting = false;
            self.next = if self.next.is_some() {
                None
            } else {
                Some(now + frames.frames[self.frame].duration)
            };
            return true;
        }
        false
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.next.filter(|_| !self.waiting)
    }

    pub(crate) fn failed(&self) -> bool {
        matches!(self.stopped, Some(DecodeStop::Failed(_)))
    }

    pub(crate) fn native_video(&self) -> Option<(i32, &str)> {
        let DecodeStop::NativeVideo = self.stopped? else {
            return None;
        };
        let target = self.target.as_ref()?;
        target
            .path
            .is_absolute()
            .then_some((target.file, target.path.to_str()?))
    }

    pub fn hint(&self) -> &'static str {
        if let Some(stop) = self.stopped {
            match stop {
                DecodeStop::Failed(error) => error,
                DecodeStop::NativeVideo => "系统播放器",
            }
        } else if self
            .frames
            .as_ref()
            .is_some_and(|frames| !frames.more && frames.frames.len() == 1)
        {
            "静态帧 · o 用系统程序打开"
        } else if self.frames.is_some() {
            if self.next.is_some() {
                "Space 暂停"
            } else {
                "Space 继续"
            }
        } else {
            "正在准备动图…"
        }
    }

    pub fn frame_index(&self) -> Option<usize> {
        self.frames.as_ref().map(|_| self.serial)
    }

    pub fn frame_rgba(&self) -> Option<(&[u8], (u32, u32))> {
        let frames = self.frames.as_ref()?;
        Some((&frames.frames[self.frame].rgba, frames.size))
    }
    pub(crate) fn shared_frame(&self) -> Option<(SharedPixels, (u32, u32))> {
        let frames = self.frames.as_ref()?;
        Some((
            SharedPixels(frames.frames[self.frame].rgba.clone()),
            frames.size,
        ))
    }
    pub fn image(&self) -> Option<DynamicImage> {
        let frames = self.frames.as_ref()?;
        RgbaImage::from_raw(
            frames.size.0,
            frames.size.1,
            frames.frames[self.frame].rgba.to_vec(),
        )
        .map(DynamicImage::ImageRgba8)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct InlinePool {
    slots: [Player; MAX_INLINE_SLOTS],
    seen: [bool; MAX_INLINE_SLOTS],
    deferred: Vec<(i32, String, (u32, u32))>,
}

impl Default for InlinePool {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| {
                Player::with_limits(INLINE_SLOT_BUDGET, INLINE_MAX_FRAMES)
            }),
            seen: [false; MAX_INLINE_SLOTS],
            deferred: Vec::new(),
        }
    }
}

impl InlinePool {
    pub fn native_with_waker(wake: Arc<dyn crate::host::WakeHandle>) -> Self {
        let mut pool = Self::default();
        for slot in &mut pool.slots {
            slot.backend = VideoBackend::Native;
            slot.wake = Some(wake.clone());
        }
        pool
    }
    pub fn terminal_with_waker(wake: Arc<dyn crate::host::WakeHandle>) -> Self {
        let mut pool = Self::default();
        for slot in &mut pool.slots {
            slot.backend = VideoBackend::Terminal;
            slot.wake = Some(wake.clone());
        }
        pool
    }
    pub fn frame_index(&self, id: i32) -> Option<usize> {
        self.slots
            .iter()
            .find(|s| s.target.as_ref().is_some_and(|t| t.file == id))?
            .frame_index()
    }

    pub fn frame_rgba(&self, id: i32) -> Option<(&[u8], (u32, u32))> {
        self.slots
            .iter()
            .find(|s| s.target.as_ref().is_some_and(|t| t.file == id))?
            .frame_rgba()
    }
    pub(crate) fn shared_frame(&self, id: i32) -> Option<(SharedPixels, (u32, u32))> {
        self.slots
            .iter()
            .find(|s| s.target.as_ref().is_some_and(|t| t.file == id))?
            .shared_frame()
    }
    pub(crate) fn native_video(&self, id: i32) -> Option<&str> {
        self.slots
            .iter()
            .filter_map(Player::native_video)
            .find_map(|(file, path)| (file == id).then_some(path))
    }
    pub fn begin_frame(&mut self) {
        self.deferred.clear();
        self.seen = [false; MAX_INLINE_SLOTS];
    }

    fn starting_count(&self) -> usize {
        self.slots.iter().filter(|slot| slot.starting()).count()
    }

    pub fn request(&mut self, file: i32, path: &str, bounds: (u32, u32)) -> Option<(usize, usize)> {
        let slot_index = if let Some(index) = self
            .slots
            .iter()
            .position(|slot| slot.target.as_ref().is_some_and(|t| t.file == file))
        {
            index
        } else if let Some(index) = self.slots.iter().position(|slot| !slot.is_requested()) {
            index
        } else {
            // Earlier rows may be new when scrolling upward. Keep the old slots
            // until all visible rows have had a chance to claim them.
            if self.deferred.len() < MAX_INLINE_SLOTS
                && !self.deferred.iter().any(|(id, ..)| *id == file)
            {
                self.deferred.push((file, path.to_owned(), bounds));
            }
            return None;
        };
        self.seen[slot_index] = true;
        let allow_spawn = self.starting_count() < MAX_INLINE_STARTS;
        self.slots[slot_index].request_with_spawn(file, path, bounds, allow_spawn);
        self.slots[slot_index]
            .frame_index()
            .map(|frame| (slot_index, frame))
    }

    pub fn changed_slot(&self, file: i32, path: &str, bounds: (u32, u32)) -> Option<usize> {
        self.slots.iter().position(|s| {
            s.target.as_ref().is_some_and(|t| {
                t.file == file && (t.path != Path::new(path) || t.bounds != bounds)
            })
        })
    }
    pub fn image(&self, slot: usize) -> Option<DynamicImage> {
        self.slots.get(slot)?.image()
    }

    pub fn finish_frame(&mut self) -> Vec<usize> {
        let mut evicted = Vec::new();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if !self.seen[index] && slot.is_requested() {
                slot.stop();
                evicted.push(index);
            }
        }
        for (&index, (file, path, bounds)) in evicted.iter().zip(self.deferred.drain(..)) {
            self.slots[index].request_with_spawn(file, &path, bounds, false);
        }
        self.kick_pending();
        evicted
    }

    pub fn stop_all(&mut self) -> bool {
        let mut stopped = false;
        self.deferred.clear();
        self.seen = [false; MAX_INLINE_SLOTS];
        for slot in &mut self.slots {
            if slot.is_requested() {
                stopped = true;
            }
            slot.stop();
        }
        stopped
    }

    fn kick_pending(&mut self) {
        let mut active = self.starting_count();
        if active >= MAX_INLINE_STARTS {
            return;
        }
        for slot in &mut self.slots {
            if active >= MAX_INLINE_STARTS {
                break;
            }
            if slot.needs_start() {
                slot.start();
                if slot.starting() {
                    active += 1;
                }
            }
        }
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for slot in &mut self.slots {
            changed |= slot.poll_with_spawn(now, false);
        }
        self.kick_pending();
        changed
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.slots.iter().filter_map(Player::deadline).min()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn active_count(&self) -> usize {
        self.slots.iter().filter(|slot| slot.is_requested()).count()
    }
}

#[cfg(all(
    feature = "terminal-ffmpeg",
    not(any(target_os = "ios", target_os = "android"))
))]
pub fn has_ffmpeg() -> bool {
    terminal::program().is_some()
}

#[cfg(not(all(
    feature = "terminal-ffmpeg",
    not(any(target_os = "ios", target_os = "android"))
)))]
pub fn has_ffmpeg() -> bool {
    false
}

/// One small still for a sticker without a TDLib thumbnail. The existing
/// image worker calls this; no player, streaming queue or external process.
pub(crate) fn sticker_poster(path: &str) -> Result<RgbaImage, &'static str> {
    const ERROR: &str = "无法生成贴纸预览";
    let target = Target {
        file: 0,
        path: path.into(),
        bounds: (160, 160),
        budget: 2 * 160 * 160 * 4,
        max_frames: 1,
    };
    let mut file = BufReader::new(File::open(path).map_err(|_| ERROR)?);
    let mut magic = [0; 4];
    file.read_exact(&mut magic).map_err(|_| ERROR)?;
    file.rewind().map_err(|_| ERROR)?;
    let cancel = AtomicBool::new(false);
    let mut frames = match magic {
        [0x1f, 0x8b, 8, _] => tgs::decode(&target, &cancel, file, None)?,
        [0x1a, 0x45, 0xdf, 0xa3] => webm::decode(&target, &cancel, file, None)?,
        _ => return Err(ERROR),
    };
    let pixels = Arc::unwrap_or_clone(frames.frames.pop().ok_or(ERROR)?.rgba);
    RgbaImage::from_raw(frames.size.0, frames.size.1, pixels).ok_or(ERROR)
}

#[cfg(test)]
fn decode(target: &Target, cancel: &AtomicBool) -> Result<Frames, DecodeStop> {
    decode_for_player(VideoBackend::Native, target, cancel, None)
}

type Publish<'a> = dyn Fn(Frames) -> Result<(), &'static str> + 'a;
fn decode_for_player(
    backend: VideoBackend,
    target: &Target,
    cancel: &AtomicBool,
    publish: Option<&Publish<'_>>,
) -> Result<Frames, DecodeStop> {
    const READ: DecodeStop = DecodeStop::Failed("无法读取动图 · o 用系统程序打开");
    if target.bounds.0 == 0 || target.bounds.1 == 0 {
        return Err(DecodeStop::Failed("动图尺寸无效"));
    }
    let mut file = BufReader::new(File::open(&target.path).map_err(|_| READ)?);
    let mut magic = [0; 12];
    file.read_exact(&mut magic).map_err(|_| READ)?;
    file.rewind().map_err(|_| READ)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(READ);
    }
    // Inspect the file itself, not the extension of a TDLib cache entry.
    if magic.starts_with(&[0x1f, 0x8b, 8]) {
        return tgs::decode(target, cancel, file, publish).map_err(DecodeStop::Failed);
    }
    // Only native MP4 goes to a system surface. WebM needs its own alpha plane.
    let is_webm = magic.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]);
    if &magic[4..8] != b"ftyp" && !is_webm {
        return decode_image(
            target,
            cancel,
            file,
            image::guess_format(&magic).ok(),
            publish,
        )
        .map_err(DecodeStop::Failed);
    }
    if is_webm {
        match webm::decode(target, cancel, file, publish) {
            Ok(frames) => return Ok(frames),
            Err(error) if backend == VideoBackend::Native => {
                // Never route a failed alpha stream to an opaque video surface.
                return Err(DecodeStop::Failed(error));
            }
            Err(_) => {}
        }
    }
    if backend == VideoBackend::Native {
        if SYSTEM_VIDEO && target.path.is_absolute() {
            return Err(DecodeStop::NativeVideo);
        }
        return Err(DecodeStop::Failed("当前无法播放此视频动图"));
    }
    #[cfg(all(
        feature = "terminal-ffmpeg",
        not(any(target_os = "ios", target_os = "android"))
    ))]
    {
        terminal::decode_video(terminal::program(), target, cancel, publish)
            .map_err(DecodeStop::Failed)
    }
    #[cfg(not(all(
        feature = "terminal-ffmpeg",
        not(any(target_os = "ios", target_os = "android"))
    )))]
    Err(DecodeStop::Failed("当前终端不支持视频动图"))
}

fn frame_limit(size: (u32, u32), budget: usize, max_frames: usize) -> usize {
    let bytes = frame_bytes(size);
    if bytes == 0 {
        return 0;
    }
    // Reserve one more raw frame for preparing the visible image.
    (budget / bytes).saturating_sub(1).min(max_frames)
}

fn frame_bytes((w, h): (u32, u32)) -> usize {
    (w as usize)
        .checked_mul(h as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .unwrap_or(0)
}

fn decode_image(
    target: &Target,
    cancel: &AtomicBool,
    file: BufReader<File>,
    format: Option<image::ImageFormat>,
    publish: Option<&Publish<'_>>,
) -> Result<Frames, &'static str> {
    use image::{
        ImageFormat,
        codecs::{png::PngDecoder, webp::WebPDecoder},
    };
    const ERROR: &str = "无法解码动图 · o 用系统程序打开";
    let mut frames = Vec::new();
    let mut streaming = false;
    let mut deadline = Instant::now() + DECODE_TIMEOUT;
    let mut source = file.into_inner();
    loop {
        source.rewind().map_err(|_| ERROR)?;
        let file = BufReader::new(source.try_clone().map_err(|_| ERROR)?);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(32 * 1024 * 1024);
        limits.max_image_width = Some(32768);
        limits.max_image_height = Some(32768);
        let dimensions = |(w, h): (u32, u32)| {
            if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 4_000_000 {
                return Err("动图像素超出预览限制 · o 用系统程序打开");
            }
            Ok((w, h))
        };
        let ((width, height), mut frames_iter) = match format {
            Some(ImageFormat::Gif) => {
                let mut decoder = GifDecoder::new(file).map_err(|_| ERROR)?;
                decoder.set_limits(limits).map_err(|_| ERROR)?;
                (dimensions(decoder.dimensions())?, decoder.into_frames())
            }
            Some(ImageFormat::WebP) => {
                let mut decoder = WebPDecoder::new(file).map_err(|_| ERROR)?;
                decoder.set_limits(limits).map_err(|_| ERROR)?;
                (dimensions(decoder.dimensions())?, decoder.into_frames())
            }
            Some(ImageFormat::Png) => {
                let decoder = PngDecoder::with_limits(file, limits).map_err(|_| ERROR)?;
                (
                    dimensions(decoder.dimensions())?,
                    decoder.apng().map_err(|_| ERROR)?.into_frames(),
                )
            }
            _ => return Err(ERROR),
        };
        let size = crate::resample::fit(
            width,
            height,
            target.bounds.0.min(width),
            target.bounds.1.min(height),
        );
        // Current, queued and producer chunks share one fixed RGBA budget.
        // Loop by rewinding the original handle, never by reopening a path.
        let limit = frame_limit(size, target.budget, target.max_frames);
        let cold_chunk = (limit / 3).min(10);
        // Keep small loops cached, but retain less lookahead for a stream.
        let mut chunk = if streaming {
            cold_chunk.min(2)
        } else {
            cold_chunk
        };
        if publish.is_some() && chunk == 0 {
            return Err(ERROR);
        }
        let mut count = 0;
        // next() itself decodes and composites a full canvas. Check before it,
        // not just inside a for loop after the allocation has already happened.
        while publish.is_some() || count < limit {
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return Err(ERROR);
            }
            let Some(frame) = frames_iter.next() else {
                break;
            };
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return Err(ERROR);
            }
            let frame = frame.map_err(|_| ERROR)?;
            count += 1;
            // With one-frame chunks, look ahead just once so a still image
            // doesn't turn into a continuously re-decoded animation.
            if chunk == 1
                && !streaming
                && count == 2
                && let Some(push) = publish
            {
                push(Frames {
                    size,
                    frames: std::mem::take(&mut frames),
                    more: true,
                })?;
                streaming = true;
                deadline = Instant::now() + DECODE_TIMEOUT;
            }
            let (numerator, denominator) = frame.delay().numer_denom_ms();
            let duration = if numerator == 0 {
                100
            } else {
                u64::from(numerator / denominator).clamp(16, 10_000)
            };
            let source = frame.into_buffer();
            let rgba = if (width, height) == size {
                source
            } else {
                crate::resample::crop_resize(
                    &DynamicImage::ImageRgba8(source),
                    (0, 0, width, height),
                    size.0,
                    size.1,
                )
            };
            frames.push(Frame {
                rgba: Arc::new(rgba.into_raw()),
                duration: Duration::from_millis(duration),
            });
            if frames.len() == chunk
                && (streaming || chunk > 1)
                && let Some(push) = publish
            {
                streaming = true;
                push(Frames {
                    size,
                    frames: std::mem::take(&mut frames),
                    more: true,
                })?;
                // Waiting for the consumer (including pause) isn't decode time.
                deadline = Instant::now() + DECODE_TIMEOUT;
                chunk = chunk.min(2);
            }
        }
        if count == 0 || cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return Err(ERROR);
        }
        if !streaming {
            return Ok(Frames {
                size,
                frames,
                more: false,
            });
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn gif_fixture() -> crate::staging::TemporaryImage {
    use image::{Delay, Frame as GifFrame, Rgba, codecs::gif::GifEncoder};
    let (file, stream) = crate::staging::temporary_file("gif").unwrap();
    let mut encoder = GifEncoder::new(stream);
    for color in [Rgba([200, 10, 20, 255]), Rgba([30, 40, 200, 255])] {
        encoder
            .encode_frame(GifFrame::from_parts(
                RgbaImage::from_pixel(24, 12, color),
                0,
                0,
                Delay::from_numer_denom_ms(100, 1),
            ))
            .unwrap();
    }
    drop(encoder);
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_apng_and_webp_use_file_signatures_and_keep_frame_delays() {
        // Two 1x1 frames. Use the existing lossless encoder for WebP's VP8L
        // chunks; the image crate only writes single-frame RIFF containers.
        fn chunk(out: &mut Vec<u8>, code: &[u8; 4], payload: &[u8]) {
            out.extend_from_slice(code);
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(payload);
            if payload.len() % 2 == 1 {
                out.push(0);
            }
        }
        let mut webp = b"WEBP".to_vec();
        chunk(&mut webp, b"VP8X", &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        chunk(&mut webp, b"ANIM", &[0; 6]);
        let mut apng = Vec::new();
        let mut encoder = png::Encoder::new(&mut apng, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_animated(2, 0).unwrap();
        encoder.set_frame_delay(150, 1000).unwrap();
        let mut writer = encoder.write_header().unwrap();
        for rgb in [[255, 0, 0], [0, 0, 255]] {
            writer.write_image_data(&rgb).unwrap();
            let mut encoded = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut encoded)
                .encode(&rgb, 1, 1, image::ExtendedColorType::Rgb8)
                .unwrap();
            let mut frame = vec![0; 16];
            frame[12] = 150;
            frame[15] = 2; // replace, not alpha blend over the previous frame
            frame.extend_from_slice(&encoded[12..]);
            chunk(&mut webp, b"ANMF", &frame);
        }
        writer.finish().unwrap();
        let mut riff = Vec::new();
        chunk(&mut riff, b"RIFF", &webp);
        for bytes in [apng, riff] {
            let (file, handle) = crate::staging::temporary_file("dat").unwrap();
            drop(handle);
            std::fs::write(&file.path, bytes).unwrap();
            let mut target = Target {
                file: 1,
                path: file.path.clone(),
                bounds: (80, 80),
                budget: INLINE_SLOT_BUDGET,
                max_frames: INLINE_MAX_FRAMES,
            };
            let frames = decode(&target, &AtomicBool::new(false)).unwrap();
            assert_eq!(frames.size, (1, 1));
            assert_eq!(frames.frames.len(), 2);
            assert_eq!(frames.frames[0].duration, Duration::from_millis(150));
            assert_eq!(&*frames.frames[1].rgba, &[0, 0, 255, 255]);
            target.max_frames = 1;
            assert_eq!(
                decode(&target, &AtomicBool::new(false))
                    .unwrap()
                    .frames
                    .len(),
                1
            );
            assert!(decode(&target, &AtomicBool::new(true)).is_err());
        }
    }

    #[test]
    fn invalid_images_never_hand_off_to_video() {
        let file = gif_fixture();
        let mut data = std::fs::read(&file.path).unwrap();
        data[6..10].copy_from_slice(&[0x00, 0x10, 0x00, 0x10]); // 4096² canvas
        let target = Target {
            file: 17,
            path: file.path.clone(),
            bounds: (80, 80),
            budget: INLINE_SLOT_BUDGET,
            max_frames: INLINE_MAX_FRAMES,
        };
        let mut player = Player::default();
        player.target = Some(target.clone());
        for bytes in [
            data.as_slice(),
            b"broken image",
            b"RIFF\0\0\0\0WEBP",
            b"GIF89a",
        ] {
            std::fs::write(&file.path, bytes).unwrap();
            player.stopped = decode(&target, &AtomicBool::new(false)).err();
            assert!(matches!(player.stopped, Some(DecodeStop::Failed(_))));
            assert!(player.native_video().is_none());
        }
        player.stopped = Some(DecodeStop::NativeVideo);
        player.target.as_mut().unwrap().path = "relative.mp4".into();
        assert!(player.native_video().is_none());
    }

    #[test]
    fn native_mp4_handoff_is_not_a_decode_failure_or_a_frame_timer() {
        let (file, output) = crate::staging::temporary_file("dat").unwrap();
        drop(output);
        std::fs::write(&file.path, b"\0\0\0\x10ftypisom\0\0\0\0").unwrap();
        let path = file.path.to_str().unwrap();
        let mut player = Player::native_with_waker(Arc::new(crate::host::NoopWaker));
        player.request(77, path, (192, 192));
        let end = Instant::now() + Duration::from_secs(5);
        while !player.poll(Instant::now()) {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(player.native_video(), Some((77, path)));
        assert!(!player.failed());
        assert!(player.deadline().is_none());
        player.request(77, path, (192, 192));
        assert!(player.job.is_none());
        player.stop();
        assert!(player.native_video().is_none());
    }

    #[test]
    fn tgs_prefetch_sleeps_while_paused_and_shares_ui_pixels() {
        struct Wake(mpsc::Sender<()>);
        impl crate::host::WakeHandle for Wake {
            fn wake(&self) {
                let _ = self.0.send(());
            }
        }
        let (tx, rx) = mpsc::channel();
        let mut player = Player::native_with_waker(Arc::new(Wake(tx)));
        let fixture = tgs_fixture();
        player.request(1, fixture.path.to_str().unwrap(), (192, 192));
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let now = Instant::now();
        assert!(player.poll(now));
        assert!(player.toggle(now));
        let (held, _) = player.shared_frame().unwrap();
        assert_eq!(
            held.as_ref().as_ptr(),
            player.frame_rgba().unwrap().0.as_ptr()
        );
        assert!(player.deadline().is_none());
        // Only a consumer waiting on an empty queue needs a wake. A paused
        // player may prefetch but cannot keep rescheduling the UI thread.
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        player.stop();
        assert_eq!(held.as_ref().len(), 192 * 192 * 4);
    }

    #[test]
    fn daily_four_long_animations_stream_without_starving_new_slots() {
        use image::{Delay, Frame as GifFrame, Rgba, codecs::gif::GifEncoder};
        let (file, out) = crate::staging::temporary_file("gif").unwrap();
        let mut encoder = GifEncoder::new(out);
        for i in 0..17 {
            encoder
                .encode_frame(GifFrame::from_parts(
                    RgbaImage::from_pixel(8, 8, Rgba([i, 0, 0, 255])),
                    0,
                    0,
                    Delay::from_numer_denom_ms(40, 1),
                ))
                .unwrap();
        }
        drop(encoder);
        let mut pool = InlinePool::default();
        pool.begin_frame();
        for id in 1..=4 {
            pool.slots[id - 1] = Player::with_limits(4 * 8 * 8 * 4, 36);
            pool.request(id as i32, file.path.to_str().unwrap(), (8, 8));
        }
        pool.finish_frame();
        assert_eq!(pool.starting_count(), 2);
        let mut now = Instant::now();
        let timeout = now + Duration::from_secs(5);
        while pool
            .slots
            .iter()
            .any(|s| s.frame_index().unwrap_or_default() < 35)
        {
            assert!(Instant::now() < timeout);
            pool.poll(now);
            for slot in &pool.slots {
                if let Some(index) = slot.frame_index() {
                    assert_eq!(slot.frame_rgba().unwrap().0[0], (index % 17) as u8);
                }
            }
            thread::sleep(Duration::from_millis(1));
            now = pool.deadline().unwrap_or(now);
        }
        pool.stop_all();
        assert!(pool.deadline().is_none());
    }

    #[test]
    fn daily_long_gif_keeps_40ms_pacing_streams_tail_and_stops() {
        use image::{Delay, Frame as GifFrame, Rgba, codecs::gif::GifEncoder};
        let (temp, out) = crate::staging::temporary_file("gif").unwrap();
        let mut enc = GifEncoder::new(out);
        for color in 0..47 {
            enc.encode_frame(GifFrame::from_parts(
                RgbaImage::from_pixel(4, 4, Rgba([color, 0, 0, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(40, 1),
            ))
            .unwrap();
        }
        drop(enc);
        let mut player = Player::with_limits(1024, 12);
        player.request(1, temp.path.to_str().unwrap(), (4, 4));
        let mut now = Instant::now();
        let timeout = now + Duration::from_secs(5);
        for index in 0..100 {
            while !player.poll(now) {
                assert!(Instant::now() < timeout, "{}", player.hint());
                thread::sleep(Duration::from_millis(1));
                now = player.deadline().unwrap_or(now);
            }
            assert_eq!(player.frame_rgba().unwrap().0[0], index % 47);
            assert_eq!(player.frame_index(), Some(index as usize));
            let next = player.deadline().unwrap();
            assert!(next > now && next - now <= Duration::from_millis(40));
            assert!(player.frames.as_ref().unwrap().frames.len() <= 4);
            now = next;
        }
        assert!(player.toggle(now));
        assert!(!player.poll(now + Duration::from_secs(2)));
        let cancelled = player.job.as_ref().unwrap().cancel.clone();
        player.stop();
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(player.job.is_none() && player.deadline().is_none());
    }

    #[test]
    fn daily_animation_late_wakes_follow_original_frame_clock() {
        let mut p = Player::default();
        let start = Instant::now();
        let step = Duration::from_millis(40);
        p.frames = Some(Frames {
            size: (1, 1),
            more: false,
            frames: (0..4)
                .map(|i| Frame {
                    rgba: Arc::new(vec![i, 0, 0, 255]),
                    duration: step,
                })
                .collect(),
        });
        p.next = Some(start + step);
        assert!(p.poll(start + Duration::from_millis(93)));
        assert_eq!(p.frame, 2);
        assert_eq!(p.deadline(), Some(start + step * 3));
        assert!(p.poll(start + Duration::from_secs(600)));
        assert!(p.deadline().unwrap() > start + Duration::from_secs(600));
    }

    #[test]
    fn gif_decodes_multiple_frames_and_frame_capacity_is_bounded() {
        let file = gif_fixture();
        let target = Target {
            file: 1,
            path: file.path.clone(),
            bounds: (12, 12),
            budget: FRAME_BUDGET,
            max_frames: MAX_FRAMES,
        };
        let frames = decode(&target, &AtomicBool::new(false)).unwrap();
        assert_eq!(frames.size, (12, 6));
        assert_eq!(frames.frames.len(), 2);
        assert_ne!(frames.frames[0].rgba, frames.frames[1].rgba);
        for size in [(1, 1), (384, 288), (512, 512)] {
            assert!(frame_limit(size, FRAME_BUDGET, MAX_FRAMES) <= MAX_FRAMES);
            assert!(
                (frame_limit(size, FRAME_BUDGET, MAX_FRAMES) + 1) * frame_bytes(size)
                    <= FRAME_BUDGET
            );
        }
    }

    #[test]
    fn inline_pool_evicts_offscreen_animations_immediately() {
        let first = gif_fixture();
        let second = gif_fixture();
        let mut pool = InlinePool::default();
        pool.begin_frame();
        pool.request(10, first.path.to_str().unwrap(), (24, 12));
        pool.request(11, second.path.to_str().unwrap(), (24, 12));
        assert!(pool.finish_frame().is_empty());
        assert_eq!(pool.active_count(), 2);
        let timeout = Instant::now() + Duration::from_secs(3);
        while pool.deadline().is_none() {
            assert!(Instant::now() < timeout);
            pool.poll(Instant::now());
            thread::sleep(Duration::from_millis(5));
        }
        // Only file 10 remains visible in the next frame; file 11 must stop immediately.
        pool.begin_frame();
        let ready = pool.request(10, first.path.to_str().unwrap(), (24, 12));
        assert!(ready.is_some());
        let evicted = pool.finish_frame();
        assert_eq!(evicted.len(), 1);
        assert_eq!(pool.active_count(), 1);
        // No visible animations -> deadline clears to None.
        pool.begin_frame();
        assert_eq!(pool.finish_frame().len(), 1);
        assert_eq!(pool.active_count(), 0);
        assert!(pool.deadline().is_none());
    }

    #[test]
    fn upward_scroll_retains_intersecting_slots() {
        let mut pool = InlinePool::default();
        for id in 1..=4 {
            pool.request(id, "unused", (2, 2));
        }
        pool.finish_frame();
        pool.begin_frame();
        for id in 0..=3 {
            pool.request(id, "unused", (2, 2));
        }
        assert_eq!(pool.finish_frame(), vec![3]);
        assert_eq!(
            pool.slots
                .each_ref()
                .map(|p| p.target.as_ref().unwrap().file),
            [1, 2, 3, 0]
        );
    }

    #[test]
    fn zero_bounds_never_panic_and_cold_stop_drops_channel_immediately() {
        assert_eq!(frame_limit((0, 100), FRAME_BUDGET, MAX_FRAMES), 0);
        assert_eq!(frame_limit((100, 0), FRAME_BUDGET, MAX_FRAMES), 0);
        assert_eq!(
            frame_limit((u32::MAX, u32::MAX), FRAME_BUDGET, MAX_FRAMES),
            0
        );

        let mut player = Player::default();
        player.request(1, "unused", (0, 10));
        assert!(player.failed());
        assert!(player.job.is_none());

        let file = gif_fixture();
        let mut player = Player::default();
        player.request(2, file.path.to_str().unwrap(), (12, 12));
        player.stop();
        assert!(player.job.is_none());
        assert!(player.frames.is_none());
    }
}
