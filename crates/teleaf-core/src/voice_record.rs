//! Bounded voice note recording state machine and staging cleanup.
use crate::{CoreState, TdWorker, actions, send_request};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

pub const MAX_VOICE_RECORD_SECS: u32 = 300;
pub const MAX_VOICE_RECORD_BYTES: usize = 8 * 1024 * 1024;
const MAX_WAVEFORM_BARS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordingPhase {
    Idle,
    Recording {
        started_at: Instant,
        waveform: Vec<u8>,
    },
    Preview {
        duration_secs: u32,
        waveform: Vec<u8>,
        path: PathBuf,
    },
}

pub struct VoiceRecorder {
    pub phase: RecordingPhase,
    staging_path: Option<PathBuf>,
}

impl Default for VoiceRecorder {
    fn default() -> Self {
        Self {
            phase: RecordingPhase::Idle,
            staging_path: None,
        }
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        self.cleanup_temp();
    }
}

impl VoiceRecorder {
    pub fn is_recording(&self) -> bool {
        matches!(self.phase, RecordingPhase::Recording { .. })
    }

    pub fn is_preview(&self) -> bool {
        matches!(self.phase, RecordingPhase::Preview { .. })
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.phase, RecordingPhase::Idle)
    }

    fn cleanup_temp(&mut self) {
        if let Some(path) = self.staging_path.take() {
            let _ = fs::remove_file(path);
        }
    }

    pub fn start(&mut self, now: Instant) {
        self.cleanup_temp();
        self.phase = RecordingPhase::Recording {
            started_at: now,
            waveform: vec![8, 14, 18, 12],
        };
    }

    pub fn push_level(&mut self, level: u8) {
        if let RecordingPhase::Recording { waveform, .. } = &mut self.phase {
            if waveform.len() >= MAX_WAVEFORM_BARS {
                waveform.remove(0);
            }
            waveform.push(level.min(31));
        }
    }

    /// Stops recording and stages a bounded voice file (PCM/WAV or provided Ogg/Opus bytes).
    pub fn stop(&mut self, now: Instant, audio_bytes: Option<&[u8]>) -> Result<PathBuf, String> {
        let RecordingPhase::Recording {
            started_at,
            waveform,
        } = std::mem::replace(&mut self.phase, RecordingPhase::Idle)
        else {
            return Err("当前未在录音".into());
        };
        let duration_secs = now
            .saturating_duration_since(started_at)
            .as_secs()
            .clamp(1, u64::from(MAX_VOICE_RECORD_SECS)) as u32;
        if let Some(bytes) = audio_bytes
            && bytes.len() > MAX_VOICE_RECORD_BYTES
        {
            return Err("录音文件超出 8 MiB 预算上限".into());
        }
        let mut nonce = [0u8; 8];
        getrandom::getrandom(&mut nonce).map_err(|e| format!("无法生成录音文件名：{e}"))?;
        let path = std::env::temp_dir().join(format!(
            "teleaf-voice-{:016x}.ogg",
            u64::from_ne_bytes(nonce)
        ));
        let Some(bytes) = audio_bytes.filter(|b| !b.is_empty()) else {
            return Err("当前版本暂未开放本机麦克风录音".into());
        };
        let payload = bytes.to_vec();
        write_staging(&path, &payload)?;
        self.staging_path = Some(path.clone());
        self.phase = RecordingPhase::Preview {
            duration_secs,
            waveform,
            path: path.clone(),
        };
        Ok(path)
    }

    pub fn cancel(&mut self) {
        self.phase = RecordingPhase::Idle;
        self.cleanup_temp();
    }
}

/// Encodes 5-bit Telegram voice waveform samples into base64.
pub fn encode_waveform_5bit(bars: &[u8]) -> String {
    let mut packed = Vec::with_capacity((bars.len() * 5).div_ceil(8));
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for &sample in bars.iter().take(MAX_WAVEFORM_BARS) {
        acc |= u32::from(sample & 0x1F) << bits;
        bits += 5;
        while bits >= 8 {
            packed.push((acc & 0xFF) as u8);
            acc >>= 8;
            bits -= 8;
        }
    }
    if bits > 0 {
        packed.push((acc & 0xFF) as u8);
    }
    STANDARD.encode(packed)
}

fn write_staging(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(path)
        .map_err(|e| format!("无法创建临时语音文件：{e}"))?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| format!("写入语音文件失败：{e}"))
}

impl CoreState {
    pub fn start_voice_recording(&mut self, now: Instant) {
        if self.store.active_chat.is_none() {
            self.notice = Some("请先打开一个会话".into());
            return;
        }
        self.voice_recorder.start(now);
        self.notice = Some("正在录制语音消息…".into());
        self.notice_error = false;
    }

    pub fn stop_voice_recording(&mut self, now: Instant, audio_bytes: Option<&[u8]>) {
        match self.voice_recorder.stop(now, audio_bytes) {
            Ok(_) => {
                self.notice = Some("录音已完成，可试听、发送或取消".into());
                self.notice_error = false;
            }
            Err(err) => {
                self.notice = Some(err);
                self.notice_error = true;
            }
        }
    }

    pub fn cancel_voice_recording(&mut self) {
        self.voice_recorder.cancel();
        self.notice = None;
    }

    pub fn send_recorded_voice(&mut self, worker: &TdWorker) -> bool {
        let Some(chat_id) = self.store.active_chat else {
            return false;
        };
        let RecordingPhase::Preview {
            duration_secs,
            waveform,
            path,
        } = self.voice_recorder.phase.clone()
        else {
            return false;
        };
        let waveform_b64 = encode_waveform_5bit(&waveform);
        let path_str = path.to_string_lossy().into_owned();
        let req = actions::send_voice_note(chat_id, &path_str, duration_secs as i32, &waveform_b64);
        if send_request(self, worker, req) {
            // Keep staged path until replaced/cancelled; reset UI phase to Idle.
            self.voice_recorder.phase = RecordingPhase::Idle;
            self.notice = Some("语音消息已发送".into());
            self.notice_error = false;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{auth::AuthFlow, host::TestHost, tdlib::TdCommand};
    use std::{sync::Arc, time::Duration};

    #[test]
    fn voice_recorder_stages_encodes_waveform_and_sends_input_message_voice_note() {
        let mut s = CoreState::new(AuthFlow::empty(), Arc::new(TestHost::default()));
        s.auth.state = "authorizationStateReady".into();
        s.store.open(12);
        let (worker, rx) = TdWorker::test_pair();
        let t0 = Instant::now();
        s.start_voice_recording(t0);
        assert!(s.voice_recorder.is_recording());
        s.stop_voice_recording(t0 + Duration::from_secs(1), None);
        assert!(s.notice_error);
        assert!(!s.voice_recorder.is_preview());

        s.start_voice_recording(t0);
        s.voice_recorder.push_level(25);
        s.stop_voice_recording(
            t0 + Duration::from_secs(3),
            Some(b"OggS\0test-opus-payload"),
        );
        assert!(s.voice_recorder.is_preview());
        assert!(s.send_recorded_voice(&worker));
        assert!(!s.voice_recorder.is_active());
        let sent: Vec<serde_json::Value> = rx
            .try_iter()
            .filter_map(|c| match c {
                TdCommand::Request(v) => Some(v),
                _ => None,
            })
            .collect();
        assert_eq!(
            sent[0]["input_message_content"]["@type"],
            "inputMessageVoiceNote"
        );
        assert_eq!(sent[0]["input_message_content"]["duration"], 3);
    }
}
