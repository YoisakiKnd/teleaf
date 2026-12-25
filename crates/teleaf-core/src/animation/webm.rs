//! The WebM sticker subset: one VP9 video track, unlaced blocks and optional
//! BlockAdditional #1 (a second VP9 stream containing straight alpha in Y).
//! Parse slices of one bounded input. No seeking, nested generic EBML tree,
//! external resources or allocations based on container-provided lengths.
use super::{DECODE_TIMEOUT, Frame, Frames, Publish, Target, frame_limit};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use std::{
    fs::File,
    io::{BufReader, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use vp9dec::{Decoder, DecoderLimits, Frame as Picture, PlaneData};

const ERROR: &str = "无法播放 WebM 视频贴纸，保留缩略图";
const MAX_BYTES: usize = 1024 * 1024;
const MAX_PACKETS: usize = 180;
const EDGE: u32 = 512;
const SEGMENT: u64 = 0x18538067;
const CLUSTER: u64 = 0x1f43b675;

type Result<T> = std::result::Result<T, &'static str>;

fn uint(bytes: &[u8]) -> Result<u64> {
    if !(1..=8).contains(&bytes.len()) {
        return Err(ERROR);
    }
    Ok(bytes.iter().fold(0u64, |n, &b| n << 8 | u64::from(b)))
}

// IDs keep the marker bit, sizes and track numbers don't.
fn vint(input: &mut &[u8], id: bool) -> Result<u64> {
    let len = input.first().ok_or(ERROR)?.leading_zeros() as usize + 1;
    let max_len = if id { 4 } else { 8 };
    if len > max_len {
        return Err(ERROR);
    }
    let raw = uint(input.split_off(..len).ok_or(ERROR)?)?;
    if id {
        return Ok(raw);
    }
    let marker = 1u64 << (len * 7);
    let n = raw - marker;
    Ok(if n == marker - 1 { u64::MAX } else { n })
}

struct Elements<'a>(&'a [u8]);
impl<'a> Iterator for Elements<'a> {
    type Item = Result<(u64, &'a [u8])>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let mut input = std::mem::take(&mut self.0);
        Some((|| {
            let id = vint(&mut input, true)?;
            let size = vint(&mut input, false)?;
            let len = if size == u64::MAX && matches!(id, SEGMENT | CLUSTER) {
                input.len()
            } else {
                usize::try_from(size).map_err(|_| ERROR)?
            };
            let (body, rest) = input.split_at_checked(len).ok_or(ERROR)?;
            self.0 = rest;
            Ok((id, body))
        })())
    }
}

fn field(input: &[u8], wanted: u64) -> Result<Option<&[u8]>> {
    let mut found = None;
    for entry in Elements(input) {
        let (id, body) = entry?;
        if id == wanted && found.replace(body).is_some() {
            return Err(ERROR);
        }
    }
    Ok(found)
}
fn number(input: &[u8], id: u64, default: u64) -> Result<u64> {
    field(input, id)?
        .map(uint)
        .transpose()
        .map(|n| n.unwrap_or(default))
}

struct Packet<'a> {
    video: &'a [u8],
    alpha: Option<&'a [u8]>,
    time: u64,
    duration: u64,
}
struct Clip<'a> {
    size: (u32, u32),
    hd: bool,
    full_range: bool,
    packets: Vec<Packet<'a>>,
}

fn additional(group: &[u8]) -> Result<Option<&[u8]>> {
    let mut alpha = None;
    for element in Elements(field(group, 0x75a1)?.unwrap_or_default()) {
        let (id, more) = element?;
        if id == 0xa6 && number(more, 0xee, 1)? == 1 {
            let data = field(more, 0xa5)?.ok_or(ERROR)?;
            if data.is_empty() || alpha.replace(data).is_some() {
                return Err(ERROR);
            }
        }
    }
    Ok(alpha)
}

fn parse(data: &[u8]) -> Result<Clip<'_>> {
    let header = field(data, 0x1a45dfa3)?.ok_or(ERROR)?;
    if field(header, 0x4282)? != Some(b"webm".as_slice()) {
        return Err(ERROR);
    }
    let segment = field(data, SEGMENT)?.ok_or(ERROR)?;
    let info = field(segment, 0x1549a966)?.unwrap_or_default();
    let scale = number(info, 0x2ad7b1, 1_000_000)?;
    let tracks = field(segment, 0x1654ae6b)?.ok_or(ERROR)?;
    let mut video = None;
    for entry in Elements(tracks) {
        let (id, track) = entry?;
        if id == 0xae && number(track, 0x83, 0)? == 1 && video.replace(track).is_some() {
            return Err(ERROR);
        }
    }
    let track = video.ok_or(ERROR)?;
    let track_id = number(track, 0xd7, 0)?;
    if track_id == 0
        || scale == 0
        || field(track, 0x86)? != Some(b"V_VP9".as_slice())
        || field(track, 0x6d80)?.is_some()
    {
        return Err(ERROR);
    }
    let video = field(track, 0xe0)?.ok_or(ERROR)?;
    let w = number(video, 0xb0, 0)?;
    let h = number(video, 0xba, 0)?;
    if !(1..=EDGE as u64).contains(&w) || !(1..=EDGE as u64).contains(&h) {
        return Err(ERROR);
    }
    let colour = field(video, 0x55b0)?.unwrap_or_default();
    let mut alpha = number(video, 0x53c0, 0)? != 0;
    let default = number(track, 0x23e383, 0)?;
    let mut packets = Vec::new();
    for entry in Elements(segment) {
        let (id, cluster) = entry?;
        if id != CLUSTER {
            continue;
        }
        let base = number(cluster, 0xe7, 0)?;
        for block in Elements(cluster) {
            let (kind, body) = block?;
            let mut data = match kind {
                0xa0 => field(body, 0xa1)?.ok_or(ERROR)?,
                0xa3 => body,
                _ => continue,
            };
            if vint(&mut data, false)? != track_id {
                continue;
            }
            let ([hi, lo, flags], video) = data.split_first_chunk::<3>().ok_or(ERROR)?;
            if flags & 6 != 0 || video.is_empty() || packets.len() >= MAX_PACKETS {
                return Err(ERROR);
            }
            let offset = i16::from_be_bytes([*hi, *lo]);
            let time = base
                .checked_add_signed(i64::from(offset))
                .and_then(|n| n.checked_mul(scale))
                .ok_or(ERROR)?;
            let (mask, duration) = if kind == 0xa0 {
                (
                    additional(body)?,
                    number(body, 0x9b, 0)?.checked_mul(scale).ok_or(ERROR)?,
                )
            } else {
                (None, 0)
            };
            alpha |= mask.is_some();
            packets.push(Packet {
                video,
                alpha: mask,
                time,
                duration,
            });
        }
    }
    if packets.is_empty() || (alpha && packets.iter().any(|p| p.alpha.is_none())) {
        return Err(ERROR);
    }
    let mut last = 33_333_333;
    for i in 0..packets.len() {
        let p = &packets[i];
        let ns = if let Some(next) = packets.get(i + 1) {
            next.time.checked_sub(p.time).ok_or(ERROR)?
        } else if p.duration != 0 {
            p.duration
        } else if default != 0 {
            default
        } else {
            last
        };
        if ns == 0 {
            return Err(ERROR);
        }
        last = ns.clamp(16_000_000, 10_000_000_000);
        packets[i].duration = last;
    }
    Ok(Clip {
        size: (w as u32, h as u32),
        hd: number(colour, 0x55b1, 2)? == 1,
        full_range: number(colour, 0x55b9, 1)? == 2,
        packets,
    })
}

fn decoder(size: (u32, u32)) -> Decoder {
    Decoder::with_limits(DecoderLimits {
        max_width: size.0,
        max_height: size.1,
        max_luma_samples: u64::from(size.0) * u64::from(size.1),
    })
}
fn picture(decoder: &mut Decoder, data: &[u8], size: (u32, u32)) -> Result<Picture> {
    let frame = decoder
        .decode_frame(data)
        .map_err(|_| ERROR)?
        .into_iter()
        .find_map(|p| p.frame)
        .ok_or(ERROR)?;
    if (frame.width, frame.height) != size
        || frame.bit_depth != 8
        || (frame.subsampling_x, frame.subsampling_y) != (1, 1)
    {
        return Err(ERROR);
    }
    Ok(frame)
}

// WebM alpha uses the entire 0..255 range, independent of the colour range.
// Convert one row at a time, then let the shared alpha-aware filter scale it.
fn rgba(
    clip: &Clip<'_>,
    size: (u32, u32),
    color: Picture,
    mask: Option<Picture>,
) -> Result<Vec<u8>> {
    let (PlaneData::U8(y), PlaneData::U8(u), PlaneData::U8(v)) = (color.y, color.u, color.v) else {
        return Err(ERROR);
    };
    let alpha = match mask.map(|p| p.y) {
        None => None,
        Some(PlaneData::U8(a)) => Some(a),
        _ => return Err(ERROR),
    };
    let (w, h) = (clip.size.0 as usize, clip.size.1 as usize);
    let stride = w.div_ceil(2);
    if y.len() != w * h
        || alpha.as_ref().is_some_and(|a| a.len() != y.len())
        || u.len() != stride * h.div_ceil(2)
        || v.len() != u.len()
    {
        return Err(ERROR);
    }
    // Integer BT.601 / BT.709 coefficients scaled by 256.
    let (offset, cy, rv, gu, gv, bu) = match (clip.full_range, clip.hd) {
        (false, false) => (16, 298, 409, 100, 208, 516),
        (false, true) => (16, 298, 459, 55, 136, 541),
        (true, false) => (0, 256, 359, 88, 183, 454),
        (true, true) => (0, 256, 403, 48, 120, 475),
    };
    let clamp = |x: i32| ((x + 128) >> 8).clamp(0, 255) as u8;
    let mut row = 0;
    let image = crate::resample::scanlines(clip.size, size, 4, |buf| {
        for (x, out) in buf.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = row * w + x;
            let j = row / 2 * stride + x / 2;
            let l = (i32::from(y[i]) - offset) * cy;
            let cb = i32::from(u[j]) - 128;
            let cr = i32::from(v[j]) - 128;
            *out = [
                clamp(l + rv * cr),
                clamp(l - gu * cb - gv * cr),
                clamp(l + bu * cb),
                alpha.as_ref().map_or(255, |a| a[i]),
            ];
        }
        row += 1;
        Ok(())
    })
    .map_err(|_| ERROR)?;
    Ok(image.into_raw())
}

// A transparent WebM normally decodes two VP9 streams. On the first pass,
// try to fit a lossless replay of the resized frames in *unused* slot bytes.
// Give up permanently on overflow; never loop just a prefix. Nothing is
// persisted and no other player, file or account can access these frames.
struct Replay {
    frames: Vec<(Box<[u8]>, Duration)>,
    remaining: usize,
}
impl Replay {
    fn new(budget: usize, raw: usize, count: usize) -> Option<Self> {
        // One displayed, one queued, one producer, one scratch frame.
        let reserved = raw * 4 + count * std::mem::size_of::<(Box<[u8]>, Duration)>();
        let remaining = budget.checked_sub(reserved)?;
        Some(Self {
            frames: Vec::with_capacity(count),
            remaining,
        })
    }
    fn record(&mut self, pixels: &[u8], duration: Duration) -> bool {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        if encoder.write_all(pixels).is_err() {
            return false;
        }
        let Ok(packed) = encoder.finish() else {
            return false;
        };
        let Some(left) = self.remaining.checked_sub(packed.len()) else {
            return false;
        };
        self.remaining = left;
        self.frames.push((packed.into_boxed_slice(), duration));
        true
    }
    fn play(self, size: (u32, u32), publish: &Publish<'_>, cancel: &AtomicBool) -> Result<Frames> {
        let raw = super::frame_bytes(size);
        for (packed, duration) in self.frames.iter().cycle() {
            if cancel.load(Ordering::Relaxed) {
                return Err(ERROR);
            }
            let mut pixels = vec![0; raw];
            DeflateDecoder::new(&packed[..])
                .read_exact(&mut pixels)
                .map_err(|_| ERROR)?;
            publish(Frames {
                size,
                frames: vec![Frame {
                    rgba: Arc::new(pixels),
                    duration: *duration,
                }],
                more: true,
            })?;
        }
        Err(ERROR)
    }
}

pub(super) fn decode(
    target: &Target,
    cancel: &AtomicBool,
    file: BufReader<File>,
    publish: Option<&Publish<'_>>,
) -> Result<Frames> {
    let mut deadline = Instant::now() + DECODE_TIMEOUT;
    let len = file.get_ref().metadata().map_err(|_| ERROR)?.len();
    if len > MAX_BYTES as u64 {
        return Err(ERROR);
    }
    let mut data = Vec::with_capacity(len as usize + 1);
    file.take(len + 1)
        .read_to_end(&mut data)
        .map_err(|_| ERROR)?;
    if data.len() as u64 != len {
        return Err(ERROR);
    }
    let clip = parse(&data)?;
    let (w, h) = clip.size;
    let size = crate::resample::fit(w, h, target.bounds.0.min(w), target.bounds.1.min(h));
    let limit = frame_limit(size, target.budget, target.max_frames);
    let stream = publish.filter(|_| clip.packets.len() > limit);
    if limit == 0 || (stream.is_some() && limit < 3) {
        return Err(ERROR);
    }
    let mut frames = Vec::new();
    let mut replay = stream
        .and_then(|_| Replay::new(target.budget, super::frame_bytes(size), clip.packets.len()));
    loop {
        // Each pass starts with clean reference pictures for BOTH streams.
        let mut color = decoder(clip.size);
        let mut mask = clip.packets[0].alpha.map(|_| decoder(clip.size));
        for packet in &clip.packets {
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return Err(ERROR);
            }
            let image = picture(&mut color, packet.video, clip.size)?;
            let alpha = match (&mut mask, packet.alpha) {
                (Some(dec), Some(bytes)) => Some(picture(dec, bytes, clip.size)?),
                (None, None) => None,
                _ => return Err(ERROR),
            };
            let pixels = rgba(&clip, size, image, alpha)?;
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return Err(ERROR);
            }
            let duration = Duration::from_nanos(packet.duration);
            if let Some(cache) = &mut replay
                && !cache.record(&pixels, duration)
            {
                replay = None;
            }
            frames.push(Frame {
                rgba: Arc::new(pixels),
                duration,
            });
            if let Some(push) = stream {
                push(Frames {
                    size,
                    frames: std::mem::take(&mut frames),
                    more: true,
                })?;
                deadline = Instant::now() + DECODE_TIMEOUT;
            } else if frames.len() == limit {
                break;
            }
        }
        let Some(push) = stream else {
            return Ok(Frames {
                size,
                frames,
                more: false,
            });
        };
        if let Some(cache) = replay {
            drop((color, mask, clip));
            drop(data);
            return cache.play(size, push, cancel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{DecodeStop, Player, VideoBackend};
    // Four lossless 16x16 VP9 pictures, alternating red/green. The three
    // alpha bands are transparent, time-varying translucent, and opaque.
    const SAMPLE: &[u8] = include_bytes!("alpha.webm");

    fn target() -> (crate::staging::TemporaryImage, Target) {
        let (file, handle) = crate::staging::temporary_file("dat").unwrap();
        drop(handle);
        std::fs::write(&file.path, SAMPLE).unwrap();
        let target = Target {
            file: 77,
            path: file.path.clone(),
            bounds: (16, 16),
            budget: 1024 * 8,
            max_frames: 6,
        };
        (file, target)
    }

    #[test]
    fn webm_preserves_straight_alpha_pacing_and_color() {
        let (_file, mut target) = target();
        let frames = super::super::decode(&target, &AtomicBool::default()).unwrap();
        assert_eq!(frames.size, (16, 16));
        assert_eq!(frames.frames.len(), 4);
        for (i, frame) in frames.frames.iter().enumerate() {
            assert_eq!(frame.duration, Duration::from_millis(40));
            let rgba = &frame.rgba;
            assert_eq!(rgba[3], 0);
            assert_eq!(rgba[35], 64 + i as u8 * 32);
            assert_eq!(rgba[63], 255);
            assert!(
                rgba[32 + i % 2] > 250 && rgba[32 + (1 - i % 2)] < 4,
                "{:?}",
                &rgba[32..36]
            );
        }
        target.bounds = (8, 8);
        let small = super::super::decode(&target, &AtomicBool::default()).unwrap();
        assert_eq!(small.size, (8, 8));
        let row = &small.frames[0].rgba;
        assert_eq!((row[3], row[19], row[31]), (0, 64, 255));
        assert!(row[8] > 250);
    }

    #[test]
    fn webm_streams_across_loops_and_releases_on_stop() {
        // Both a forced overflow (no replay) and a full lossless replay.
        stream_loops(4096);
        stream_loops(8192);
    }

    fn stream_loops(budget: usize) {
        let (file, _) = target();
        let mut player = Player::with_limits(budget, 3);
        player.backend = VideoBackend::Native;
        player.request(1, file.path.to_str().unwrap(), (16, 16));
        let mut now = Instant::now();
        let end = now + Duration::from_secs(10);
        for i in 0..13 {
            while !player.poll(now) {
                assert!(Instant::now() < end, "{}", player.hint());
                std::thread::sleep(Duration::from_millis(2));
                now = player.deadline().unwrap_or(now);
            }
            let pixels = player.shared_frame().expect("VP9 frame").0;
            assert_eq!(pixels.as_ref()[35], 64 + 32 * (i % 4));
            now = player.deadline().unwrap();
        }
        assert!(player.toggle(now));
        assert!(player.deadline().is_none());
        let cancel = player.job.as_ref().unwrap().cancel.clone();
        player.stop();
        while Arc::strong_count(&cancel) > 1 {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(player.shared_frame().is_none());
    }

    #[test]
    fn webm_bad_alpha_or_bounds_never_mount_an_opaque_player() {
        let (file, target) = target();
        let mut bad = SAMPLE.to_vec();
        let alpha = parse(SAMPLE).unwrap().packets[0].alpha.unwrap();
        let start = SAMPLE
            .windows(alpha.len())
            .position(|p| p == alpha)
            .unwrap();
        bad[start..start + alpha.len()].fill(0);
        let mut missing = SAMPLE.to_vec();
        let pos = missing.windows(2).position(|p| p == [0x75, 0xa1]).unwrap();
        missing[pos + 1] = 0xa2;
        let mut mismatch = SAMPLE.to_vec();
        let pos = mismatch
            .windows(3)
            .position(|p| p == [0xb0, 0x81, 16])
            .unwrap();
        mismatch[pos + 2] = 8;
        let mut huge = vec![0; MAX_BYTES + 1];
        huge[..SAMPLE.len()].copy_from_slice(SAMPLE);
        for data in [
            &bad[..],
            &missing,
            &mismatch,
            &huge,
            &SAMPLE[..SAMPLE.len() - 1],
        ] {
            std::fs::write(&file.path, data).unwrap();
            assert!(matches!(
                super::super::decode(&target, &AtomicBool::default()),
                Err(DecodeStop::Failed(_))
            ));
        }
        for end in 0..SAMPLE.len() {
            assert!(parse(&SAMPLE[..end]).is_err());
        }
    }
}
