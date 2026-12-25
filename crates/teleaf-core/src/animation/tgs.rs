//! Telegram vector stickers are gzip-compressed Lottie, not videos. All
//! inflation, validation and rasterization belong to the player worker.
use super::{DECODE_TIMEOUT, Frame, Frames, Publish, Target, frame_limit};
use flate2::bufread::GzDecoder;
use rasterlottie::{Animation, Layer, RenderConfig, Renderer};
use serde_json::Value;
use std::{
    fs::File,
    io::{BufReader, Read},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const ERROR: &str = "无法播放 TGS 动态贴纸，保留缩略图";
const MAX_FILE: u64 = 64 * 1024;
const MAX_JSON: usize = 1024 * 1024;

// Restrict the renderer to Telegram's vector subset. In particular, the
// number of repeater copies and polystar points would otherwise be chosen
// directly by the document. No expressions, external media or font loading.
fn supported(v: &Value, depth: u8) -> bool {
    if depth > 40 {
        return false;
    }
    match v {
        Value::Number(n) => n.as_f64().is_some_and(|x| x.abs() <= 10_000_000.),
        Value::Array(items) => items.len() <= 4096 && items.iter().all(|v| supported(v, depth + 1)),
        Value::Object(obj) => {
            if obj.get("x").is_some_and(Value::is_string)
                || obj
                    .get("ef")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
            {
                return false;
            }
            match obj.get("ty").and_then(Value::as_str) {
                Some("rp") => return false,
                Some("sr")
                    if !v
                        .pointer("/pt/k")
                        .and_then(Value::as_f64)
                        .is_some_and(|n| (2.0..=256.0).contains(&n)) =>
                {
                    return false;
                }
                _ => {}
            }
            obj.values().all(|v| supported(v, depth + 1))
        }
        _ => true,
    }
}

// A small compressed file can still refer to the same precomposition
// exponentially often, or recursively. Charge every expanded occurrence.
fn layer_budget(anim: &Animation, layers: &[Layer], depth: u8, left: &mut usize) -> bool {
    if depth > 8 || layers.len() > *left {
        return false;
    }
    *left -= layers.len();
    for layer in layers {
        if let Some(id) = &layer.ref_id {
            let Some(asset) = anim.assets.iter().find(|a| &a.id == id) else {
                return false;
            };
            if !layer_budget(anim, &asset.layers, depth + 1, left) {
                return false;
            }
        }
    }
    true
}

fn parse(file: BufReader<File>) -> Result<Animation, &'static str> {
    if file.get_ref().metadata().map_err(|_| ERROR)?.len() > MAX_FILE {
        return Err(ERROR);
    }
    let mut gz = GzDecoder::new(file.take(MAX_FILE + 1));
    let mut bytes = Vec::new();
    gz.by_ref()
        .take(MAX_JSON as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ERROR)?;
    if bytes.len() > MAX_JSON
        || gz.into_inner().read(&mut [0]).map_err(|_| ERROR)? != 0
        || bytes
            .iter()
            .filter(|&&b| matches!(b, b'[' | b'{' | b','))
            .take(100_001)
            .count()
            > 100_000
    {
        return Err(ERROR);
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| ERROR)?;
    drop(bytes);
    if !supported(&value, 0) {
        return Err(ERROR);
    }
    let anim: Animation = serde_json::from_value(value).map_err(|_| ERROR)?;
    let count = anim.duration_frames();
    if !(1..=512).contains(&anim.width)
        || !(1..=512).contains(&anim.height)
        || !(1.0..=60.0).contains(&anim.frame_rate)
        || !(1.0..=180.0).contains(&count)
        || anim.layers.is_empty()
        || anim.assets.len() > 128
        || !anim.chars.is_empty()
        || anim
            .assets
            .iter()
            .any(|a| a.path.is_some() || a.base_path.is_some() || a.layers.len() > 256)
        || !layer_budget(&anim, &anim.layers, 0, &mut 512)
    {
        return Err(ERROR);
    }
    Ok(anim)
}

pub(super) fn decode(
    target: &Target,
    cancel: &AtomicBool,
    file: BufReader<File>,
    publish: Option<&Publish<'_>>,
) -> Result<Frames, &'static str> {
    let mut deadline = Instant::now() + DECODE_TIMEOUT;
    let anim = parse(file)?;
    let count = anim.duration_frames().ceil() as usize;
    let duration = Duration::from_secs_f64(1.0 / f64::from(anim.frame_rate));
    let start = anim.in_point;
    let mut config = RenderConfig::default();
    config.scale = (target.bounds.0 as f32 / anim.width as f32)
        .min(target.bounds.1 as f32 / anim.height as f32)
        .min(1.);
    if cancel.load(Ordering::Relaxed) {
        return Err(ERROR);
    }
    let prepared = Renderer::default().prepare(&anim).map_err(|_| ERROR)?;
    drop(anim);
    let mut surface = prepared
        .new_scratch_pixmap_for_config(config)
        .map_err(|_| ERROR)?;
    let size = (surface.width(), surface.height());
    let limit = frame_limit(size, target.budget, target.max_frames);
    let streaming = count > limit && publish.is_some();
    // Two frames of lookahead per stage are sufficient for vector playback.
    let chunk = (limit / 3).min(2);
    if limit == 0 || (streaming && chunk == 0) {
        return Err(ERROR);
    }
    let mut frames = Vec::new();
    let mut index = 0;
    loop {
        if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return Err(ERROR);
        }
        prepared
            .render_frame_into_pixmap(start + index as f32, config, &mut surface)
            .map_err(|_| ERROR)?;
        if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return Err(ERROR);
        }
        // tiny-skia stores premultiplied RGBA; NSH and the terminal consume
        // straight alpha. Preserve the anti-aliased edge on either theme.
        let mut pixels = surface.data().to_vec();
        for p in pixels.as_chunks_mut::<4>().0 {
            let a = u32::from(p[3]);
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        frames.push(Frame {
            rgba: Arc::new(pixels),
            duration,
        });
        index += 1;
        if !streaming && index == count.min(limit) {
            return Ok(Frames {
                size,
                frames,
                more: false,
            });
        }
        if streaming && frames.len() == chunk {
            publish.ok_or(ERROR)?(Frames {
                size,
                frames: std::mem::take(&mut frames),
                more: true,
            })?;
            deadline = Instant::now() + DECODE_TIMEOUT;
        }
        index %= count;
    }
}

#[cfg(any(test, feature = "test-support"))]
fn compressed(data: &[u8]) -> crate::staging::TemporaryImage {
    use std::io::Write;
    let (file, out) = crate::staging::temporary_file("dat").unwrap();
    let mut gz = flate2::write::GzEncoder::new(out, flate2::Compression::fast());
    gz.write_all(data).unwrap();
    gz.finish().unwrap();
    file
}

#[cfg(any(test, feature = "test-support"))]
pub fn tgs_fixture() -> crate::staging::TemporaryImage {
    // A translucent red disk moving horizontally on a transparent canvas.
    compressed(br#"{
        "tgs":1,"v":"5.7.0","fr":60,"ip":0,"op":90,"w":512,"h":512,"assets":[],
        "layers":[{"ty":4,"ind":1,"ip":0,"op":90,"st":0,"ks":{
            "p":{"a":1,"k":[{"t":0,"s":[96,256,0],"e":[416,256,0],"i":{"x":[0.67],"y":[0.67]},"o":{"x":[0.33],"y":[0.33]}},{"t":89,"s":[416,256,0]}]},
            "a":{"a":0,"k":[0,0,0]},"s":{"a":0,"k":[100,100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
            "shapes":[{"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[128,128]}},
            {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":50}}]}]
    }"#)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::Player;
    #[test]
    fn tgs_streams_transparent_vectors_and_wraps_at_the_end() {
        let fixture = tgs_fixture();
        let mut player = Player::with_limits(2 * 1024 * 1024, 36);
        player.request(9, fixture.path.to_str().unwrap(), (256, 192));
        let mut now = Instant::now();
        let until = now + Duration::from_secs(12);
        for i in 0..=90 {
            while !player.poll(now) {
                assert!(
                    Instant::now() < until && !player.failed(),
                    "{}",
                    player.hint()
                );
                std::thread::sleep(Duration::from_millis(1));
                now = player.deadline().unwrap_or(now);
            }
            let (pixels, size) = player.frame_rgba().unwrap();
            assert_eq!(size, (192, 192));
            assert_eq!(&pixels[..4], &[0; 4]);
            let x = match i {
                0 | 90 => 36,
                45 => 96,
                89 => 156,
                _ => 0,
            };
            if x > 0 {
                let idx = (96 * 192 + x) * 4;
                assert_eq!(pixels[idx], 255, "straight red at {i}");
                assert!((126..=129).contains(&pixels[idx + 3]));
            }
            let next = player.deadline().unwrap();
            assert_eq!(next - now, Duration::from_secs_f64(1. / 60.));
            now = next;
        }
        assert!(player.toggle(now));
        assert!(!player.poll(now + Duration::from_secs(2)));
        player.stop();
        assert!(player.frame_index().is_none() && player.deadline().is_none());
    }

    #[test]
    fn tgs_rejects_bombs_loops_external_media_and_unbounded_shapes() {
        let check = |bytes: &[u8]| {
            let temp = compressed(bytes);
            assert!(parse(BufReader::new(File::open(&temp.path).unwrap())).is_err());
        };
        check(&vec![b' '; MAX_JSON + 1]);
        let mut doc = serde_json::json!({"w":512,"h":512,"fr":30,"ip":0,"op":90,"layers":[{"ty":0,"refId":"A"}],"assets":[{"id":"A","layers":[{"ty":0,"refId":"A"}]}]});
        check(doc.to_string().as_bytes());
        doc["assets"] = serde_json::json!([{"id":"A","p":"external.png"}]);
        check(doc.to_string().as_bytes());
        doc["assets"] = serde_json::json!([]);
        doc["layers"] = serde_json::json!([{"ty":4,"shapes":[{"ty":"rp","c":{"k":1000000}}]}]);
        check(doc.to_string().as_bytes());
        doc["layers"] = serde_json::json!([{"ty":4}]);
        doc["w"] = serde_json::json!(50000);
        check(doc.to_string().as_bytes());
    }
}
