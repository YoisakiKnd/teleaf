//! Optional command-line decoder for the terminal host only.
use super::{DECODE_TIMEOUT, Frame, Frames, Publish, Target, frame_bytes, frame_limit};
use std::{
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
const FRAMERATE: u64 = 24;
pub(super) fn program() -> Option<&'static Path> {
    FFMPEG.get_or_init(find_ffmpeg).as_deref()
}
static FFMPEG: OnceLock<Option<PathBuf>> = OnceLock::new();

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    meta.is_file()
}

fn find_ffmpeg() -> Option<PathBuf> {
    let binary = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    if let Some(path) = std::env::var_os("PATH")
        && let Some(found) = std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(binary))
            .find(|candidate| is_executable_file(candidate))
    {
        return Some(found);
    }
    #[cfg(target_os = "macos")]
    {
        for fallback in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
            let candidate = PathBuf::from(fallback);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn decoder_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        // A GUI parent has no console to inherit. Redirecting stdio alone
        // still lets Windows open a console for every new visible animation.
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

pub(super) fn decode_video(
    program: Option<&Path>,
    target: &Target,
    cancel: &AtomicBool,
    publish: Option<&Publish<'_>>,
) -> Result<Frames, &'static str> {
    const ERROR: &str = "无法播放动图 · o 用系统程序打开";
    let program = program.ok_or("安装 ffmpeg 可播放动图 · o 用系统程序打开")?;
    let path = target.path.canonicalize().map_err(|_| ERROR)?;
    let size @ (width, height) = target.bounds;
    if width == 0 || height == 0 {
        return Err(ERROR);
    }
    let limit = frame_limit(size, target.budget, target.max_frames);
    if limit == 0 {
        return Err(ERROR);
    }
    let chunk = (limit / 4).min(2);
    let streaming = publish.is_some() && chunk > 0;
    let count = if streaming { i32::MAX as usize } else { limit };
    let filter = format!(
        "fps={FRAMERATE},scale={width}:{height}:force_original_aspect_ratio=decrease,format=rgba"
    );
    let mut child = decoder_command(program)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-format_whitelist",
            "mov,matroska,webm",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-stream_loop",
            if streaming { "-1" } else { "0" },
            "-i",
        ])
        .arg(path)
        .args([
            "-an",
            "-sn",
            "-dn",
            "-map",
            "0:v:0",
            "-vf",
            &filter,
            "-frames:v",
            &count.to_string(),
            "-threads",
            "1",
            "-f",
            "image2pipe",
            "-c:v",
            "pam",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .spawn()
        .map_err(|_| ERROR)?;
    let stdout = child.stdout.take().expect("piped stdout");
    // PAM frames carry their fitted dimensions, so letterboxing need not occupy
    // the frame budget. Only accept bounded, fixed-size RGBA frames from ffmpeg.
    let (chunks, ready) = mpsc::sync_channel(0);
    let reader = thread::spawn(move || {
        let mut frames = Vec::with_capacity(limit);
        let mut actual = None;
        let mut stream = BufReader::new(stdout);
        for _ in 0..count {
            if stream.fill_buf().ok()?.is_empty() {
                break;
            }
            let mut header = String::new();
            while !header.ends_with("ENDHDR\n") {
                if (&mut stream)
                    .take(256_u64.checked_sub(header.len() as u64)?)
                    .read_line(&mut header)
                    .ok()?
                    == 0
                {
                    return None;
                }
            }
            let mut lines = header.lines();
            if lines.next()? != "P7" {
                return None;
            }
            let w = lines.next()?.strip_prefix("WIDTH ")?.parse::<u32>().ok()?;
            let h = lines.next()?.strip_prefix("HEIGHT ")?.parse::<u32>().ok()?;
            if w == 0
                || h == 0
                || w > width
                || h > height
                || actual.is_some_and(|s| s != (w, h))
                || lines.next()? != "DEPTH 4"
            {
                return None;
            }
            actual = Some((w, h));
            let mut rgba = vec![0; frame_bytes((w, h))];
            stream.read_exact(&mut rgba).ok()?;
            frames.push(Frame {
                rgba: Arc::new(rgba),
                duration: Duration::from_nanos(1_000_000_000 / FRAMERATE),
            });
            if streaming && frames.len() == chunk {
                chunks
                    .send(Frames {
                        size: actual?,
                        frames: std::mem::take(&mut frames),
                        more: true,
                    })
                    .ok()?;
            }
        }
        Some(Frames {
            size: actual?,
            frames,
            more: false,
        })
    });
    // The reader, publisher, single queued chunk and visible chunk share
    // the same budget. Backpressure stops FFmpeg even on a long pause.
    if streaming && let Some(push) = publish {
        while !cancel.load(Ordering::Relaxed) {
            let Ok(frames) = ready.recv_timeout(DECODE_TIMEOUT) else {
                break;
            };
            if push(frames).is_err() {
                break;
            }
        }
        drop(ready);
        let _ = child.kill();
        let _ = child.wait();
        let _ = reader.join();
        return Err(ERROR);
    }
    let deadline = Instant::now() + DECODE_TIMEOUT;
    let success = loop {
        if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            break false;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => break false,
        }
    };
    if !success {
        let _ = child.kill();
        let _ = child.wait();
    }
    let frames = reader.join().map_err(|_| ERROR)?;
    if success {
        frames.ok_or(ERROR)
    } else {
        Err(ERROR)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FRAME_BUDGET, MAX_FRAMES, Player};
    use super::*;
    #[cfg(windows)]
    #[test]
    fn decoder_has_no_visible_console() {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::{
            System::{Console::GetConsoleWindow, Threading::DETACHED_PROCESS},
            UI::WindowsAndMessaging::IsWindowVisible,
        };

        // Reuse the test executable as a console program, even on hosts
        // without FFmpeg. Check that a detached terminal never opens a child console.
        const STAGE: &str = "TELEAF_TEST_DECODER_STAGE";
        let exe = std::env::current_exe().unwrap();
        let mut command = match std::env::var(STAGE).as_deref() {
            Ok("decoder") => {
                // SAFETY: these APIs only inspect this process's console.
                let hwnd = unsafe { GetConsoleWindow() };
                assert!(hwnd.is_null() || unsafe { IsWindowVisible(hwnd) } == 0);
                println!("decoder pipe ready");
                return;
            }
            Ok("gui") => {
                let mut cmd = decoder_command(&exe);
                cmd.env(STAGE, "decoder");
                cmd
            }
            _ => {
                let mut cmd = Command::new(exe);
                cmd.creation_flags(DETACHED_PROCESS).env(STAGE, "gui");
                cmd
            }
        };
        let output = command
            .args([
                "--exact",
                "animation::terminal::tests::decoder_has_no_visible_console",
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("decoder pipe ready"));
        println!("decoder pipe ready");
    }

    #[test]
    fn ffmpeg_keeps_fitted_frame_dimensions() {
        let Some(program) = find_ffmpeg() else { return };
        let (file, stream) = crate::staging::temporary_file("mp4").unwrap();
        drop(stream);
        if !Command::new(&program)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=blue:s=64x32:d=0.3",
                "-c:v",
                "mpeg4",
                "-y",
            ])
            .arg(&file.path)
            .status()
            .is_ok_and(|s| s.success())
        {
            return;
        }
        let target = Target {
            file: 1,
            path: file.path.clone(),
            bounds: (32, 32),
            budget: FRAME_BUDGET,
            max_frames: MAX_FRAMES,
        };
        let result = decode_video(Some(&program), &target, &AtomicBool::default(), None).unwrap();
        assert_eq!(result.size, (32, 16));
        assert!(!result.frames.is_empty());
        let mut player = Player::default();
        player.request(1, file.path.to_str().unwrap(), (32, 32));
        let mut now = Instant::now();
        let until = now + Duration::from_secs(8);
        // More than ten complete loops of this short clip, well past the
        // old 60-frame limit. Pause with a full queue, then close the pipe.
        while player.frame_index().unwrap_or_default() < 90 {
            assert!(
                Instant::now() < until && !player.failed(),
                "{}",
                player.hint()
            );
            player.poll(now);
            now = player.deadline().unwrap_or(now);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(player.frame_rgba().unwrap().1, (32, 16));
        assert!(player.toggle(now));
        let cancel = player.job.as_ref().unwrap().cancel.clone();
        thread::sleep(Duration::from_millis(40));
        player.stop();
        while Arc::strong_count(&cancel) > 1 {
            assert!(Instant::now() < until, "decoder did not stop");
            thread::sleep(Duration::from_millis(5));
        }
    }
    #[test]
    fn missing_ffmpeg_provides_static_fallback_hint() {
        let target = Target {
            file: 1,
            path: "/video.mp4".into(),
            bounds: (120, 80),
            budget: FRAME_BUDGET,
            max_frames: MAX_FRAMES,
        };
        let error = decode_video(None, &target, &AtomicBool::new(false), None)
            .err()
            .unwrap();
        assert!(error.contains("安装 ffmpeg") && error.contains("用系统程序打开"));
    }
}
