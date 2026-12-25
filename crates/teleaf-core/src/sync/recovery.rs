//! Session-local, manual recovery. A saved send is ambiguous after a crash:
//! Telegram may have accepted it. Never reconstruct a send request from disk.
use super::{CoreState, DraftKey, InputMode, TdWorker, send_request};
use crate::{SavedDraft, config, interaction};
use ring::aead::{Aad, LessSafeKey, Nonce};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::Instant,
};

const FORMAT: &[u8] = b"Teleaf drafts v1";
const MAX_RECORDS: usize = 16;
const MAX_TEXT: usize = 512 * 1024;
const MAX_FILE: u64 = 4 * 1024 * 1024; // JSON can escape bytes as six characters

#[cfg(test)]
mod tests;

#[derive(Serialize, Deserialize)]
struct Backup {
    key: DraftKey,
    draft: SavedDraft,
    submitted: bool,
}
impl Backup {
    fn bytes(&self) -> usize {
        self.draft.text.len() + self.draft.quote.as_ref().map_or(0, String::len)
    }
}

struct Vault {
    path: PathBuf,
    key: LessSafeKey,
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

impl Vault {
    fn load(&self) -> Result<Vec<Backup>, ()> {
        // A single instance owns the session directory. A .tmp file was
        // interrupted before commit, so only the last renamed file counts.
        remove(&self.path.with_extension("tmp")).map_err(|_| ())?;
        let file = match fs::File::open(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            result => result.map_err(|_| ())?,
        };
        let mut data = Vec::new();
        file.take(MAX_FILE + 1)
            .read_to_end(&mut data)
            .map_err(|_| ())?;
        if data.len() as u64 > MAX_FILE || data.len() < 12 {
            return Err(());
        }
        let (nonce, sealed) = data.split_at_mut(12);
        let plain = self
            .key
            .open_in_place(
                Nonce::try_assume_unique_for_key(nonce).map_err(|_| ())?,
                Aad::from(FORMAT),
                sealed,
            )
            .map_err(|_| ())?;
        let items: Vec<Backup> = serde_json::from_slice(plain).map_err(|_| ())?;
        if items.len() > MAX_RECORDS
            || items.iter().map(Backup::bytes).sum::<usize>() > MAX_TEXT
            || items.iter().any(|b| {
                b.key.0 == 0
                    || !matches!(
                        b.draft.mode,
                        InputMode::Send | InputMode::Reply(_) | InputMode::Edit(_)
                    )
            })
        {
            return Err(());
        }
        Ok(items)
    }

    fn save(&self, items: Vec<Backup>) -> Result<(), ()> {
        if items.is_empty() {
            return remove(&self.path).map_err(|_| ());
        }
        let mut nonce = [0u8; 12];
        getrandom::getrandom(&mut nonce).map_err(|_| ())?;
        let mut data = nonce.to_vec();
        serde_json::to_writer(&mut data, &items).map_err(|_| ())?;
        let tag = self
            .key
            .seal_in_place_separate_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(FORMAT),
                &mut data[12..],
            )
            .map_err(|_| ())?;
        data.extend_from_slice(tag.as_ref());
        config::write_private_file(&self.path, &self.path.with_extension("tmp"), &data)
            .map_err(|_| ())
    }
}

#[derive(Default)]
pub(super) struct Recovery {
    owner_request: Option<String>,
    vault: Option<Arc<Vault>>,
    recovered: Vec<Backup>,
    deadline: Option<Instant>,
    writing: Option<mpsc::Receiver<Result<(), ()>>>,
    has_file: bool,
}

impl Recovery {
    pub(super) fn next_deadline(&self) -> Option<Instant> {
        // Completion wakes the host. Don't spin on an overdue save while a
        // previous fsync is still in progress.
        self.deadline.filter(|_| self.writing.is_none())
    }

    pub(super) fn changed(&mut self, due: Instant) {
        if self.vault.is_some() {
            self.deadline = Some(self.deadline.map_or(due, |old| old.min(due)));
        }
    }

    fn finish_write(&mut self, wait: bool) -> bool {
        let Some(rx) = &self.writing else {
            return true;
        };
        let ok = if wait {
            matches!(rx.recv(), Ok(Ok(())))
        } else {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                result => matches!(result, Ok(Ok(()))),
            }
        };
        self.writing = None;
        if !ok {
            self.has_file = true;
        }
        ok
    }
}

impl CoreState {
    pub(crate) fn start_recovery(&mut self, worker: &TdWorker) {
        if self.demo
            || self.auth.session_config().is_none()
            || self.auth.state != "authorizationStateReady"
        {
            return;
        }
        let tag = format!("draft-owner:{}", self.next_sync_generation());
        if send_request(self, worker, json!({"@type":"getMe","@extra":tag})) {
            self.sync.recovery.owner_request = Some(tag);
        } else {
            self.recovery_error();
        }
    }

    fn recovery_error(&mut self) {
        self.notice = Some("本地草稿备份不可用，请在退出前确认已同步".into());
        self.notice_error = true;
    }

    pub(super) fn receive_draft_owner(&mut self, v: &Value, tag: &str) -> bool {
        if self.demo
            || self.auth.state != "authorizationStateReady"
            || self.sync.recovery.owner_request.as_deref() != Some(tag)
        {
            return false;
        }
        self.sync.recovery.owner_request = None;
        let Some(owner) = v["id"]
            .as_i64()
            .filter(|id| *id > 0 && v["@type"] == "user")
        else {
            self.recovery_error();
            return true;
        };
        let Some(config) = self.auth.session_config() else {
            return false;
        };
        let (path, key) = config.recovery_storage(owner);
        let vault = Arc::new(Vault { path, key });
        let Ok(recovered) = vault.load() else {
            // Do not overwrite corrupt data or a backup from a different key.
            self.recovery_error();
            return true;
        };
        let found = !recovered.is_empty();
        self.sync.recovery = Recovery {
            vault: Some(vault),
            recovered,
            has_file: found,
            ..Default::default()
        };
        if found {
            self.notice = Some("发现上次未确认的输入，请在原会话核对后手动恢复".into());
            self.notice_error = false;
        }
        if self
            .current_draft_key()
            .is_some_and(|key| self.unsynced(key))
            || self.pending_texts().next().is_some()
            || self.drafts.iter().any(|(key, _)| self.unsynced(*key))
        {
            self.sync.recovery.changed(Instant::now());
        }
        found
    }

    fn recovery_snapshot(&self) -> Vec<Backup> {
        let mut items = Vec::new();
        let mut remaining = MAX_TEXT;
        let mut push = |key, mode, text: &str, cursor, quote: &Option<String>, submitted| {
            let bytes = text.len() + quote.as_ref().map_or(0, String::len);
            if items.len() < MAX_RECORDS
                && bytes <= remaining
                && (!text.is_empty() || matches!(mode, InputMode::Reply(_)))
            {
                remaining -= bytes;
                items.push(Backup {
                    key,
                    draft: SavedDraft {
                        mode,
                        text: text.into(),
                        cursor,
                        quote: quote.clone(),
                    },
                    submitted,
                });
            }
        };
        if let Some(key) = self.current_draft_key()
            && self.editing_recovered()
        {
            push(
                key,
                self.input_mode,
                &self.draft,
                self.draft_cursor,
                &None,
                true,
            );
        }
        if let Some(key) = self.current_draft_key()
            && self.unsynced(key)
            && let Some((mode, text, cursor)) = self.draft_source()
        {
            push(
                key,
                mode,
                text,
                cursor,
                &self.reply_quote,
                self.submission_unknown(key),
            );
        }
        let mut push = |key, draft: &SavedDraft, submitted| {
            push(
                key,
                draft.mode,
                &draft.text,
                draft.cursor,
                &draft.quote,
                submitted,
            );
        };
        for (key, draft) in self.pending_texts() {
            push(key, draft, true);
        }
        for (key, draft) in self.drafts.iter().rev() {
            if self.unsynced(*key) {
                push(*key, draft, self.submission_unknown(*key));
            }
        }
        for b in &self.sync.recovery.recovered {
            push(b.key, &b.draft, b.submitted);
        }
        items
    }

    /// At most one writer; coalesce changes during I/O. The worker wakes the
    /// host when finished. Only background/exit waits for a durable checkpoint.
    pub(crate) fn checkpoint_drafts(&mut self, now: Instant, force: bool) -> bool {
        let r = &mut self.sync.recovery;
        let Some(vault) = r.vault.clone() else {
            return false;
        };
        let mut error = !r.finish_write(force);
        if r.writing.is_none() && (force || r.deadline.is_some_and(|t| t <= now)) {
            r.deadline = None;
            let items = self.recovery_snapshot();
            let r = &mut self.sync.recovery;
            if !items.is_empty() || r.has_file {
                r.has_file = !items.is_empty();
                if force {
                    error |= vault.save(items).is_err();
                } else {
                    let (tx, rx) = mpsc::channel();
                    let wake = self.host.waker();
                    let job = thread::Builder::new()
                        .name("draft-save".into())
                        .spawn(move || {
                            let _ = tx.send(vault.save(items));
                            wake.wake();
                        });
                    if job.is_ok() {
                        r.writing = Some(rx);
                    } else {
                        error = true;
                    }
                }
            }
        }
        if error {
            self.sync.recovery.has_file = true;
            self.recovery_error();
        }
        error
    }

    pub(crate) fn close_recovery(&mut self, logout: bool) {
        if !logout {
            self.checkpoint_drafts(Instant::now(), true);
        }
        let mut r = std::mem::take(&mut self.sync.recovery);
        r.finish_write(true);
        // A later login must never save the previous owner's in-memory text.
        self.sync.draft = Default::default();
        self.sync.outbox = Default::default();
        self.drafts.clear();
        self.suspended_input = None;
        self.draft.clear();
        self.reply_quote = None;
        self.input_mode = InputMode::Off;
        self.composer_focus = false;
        self.reset_draft_snapshot();
        if logout
            && let Some(config) = self.auth.session_config()
            && config.clear_recovery_storage().is_err()
        {
            self.notice = Some("退出登录时未能清除本地草稿备份".into());
            self.notice_error = true;
        }
    }

    fn checkpoint_index(&self) -> Option<usize> {
        let key = self.current_draft_key()?;
        self.sync
            .recovery
            .recovered
            .iter()
            .position(|b| b.key == key)
    }

    pub fn has_recovery(&self) -> bool {
        self.checkpoint_index().is_some()
    }

    pub fn recovery_label(&self) -> &'static str {
        if self.failed_index().is_none()
            && let Some(index) = self.checkpoint_index()
        {
            return if self.sync.recovery.recovered[index].submitted {
                "恢复上次提交（发送结果未知）"
            } else {
                "恢复上次输入"
            };
        }
        "恢复未发送的草稿"
    }

    pub(super) fn confirm_recovered_draft(
        &mut self,
        key: DraftKey,
        text: &str,
        reply: Option<i64>,
    ) {
        let r = &mut self.sync.recovery;
        let mode = reply.map_or(InputMode::Send, InputMode::Reply);
        let before = r.recovered.len();
        r.recovered.retain(|b| {
            b.key != key
                || b.submitted
                || b.draft.mode != mode
                || b.draft.text != text
                || b.draft.quote.is_some()
        });
        if before != r.recovered.len() {
            r.changed(Instant::now());
        }
    }

    pub(super) fn restore_checkpoint(&mut self) -> bool {
        let Some(index) = self.checkpoint_index() else {
            return false;
        };
        if self.has_overlay()
            || !self.draft.is_empty()
            || self.suspended_input.is_some()
            || !matches!(self.input_mode, InputMode::Send | InputMode::Off)
        {
            self.notice_error = true;
            self.notice = Some("请先处理当前草稿，再恢复上次输入".into());
            return false;
        }
        let saved = self.sync.recovery.recovered.remove(index);
        let draft = saved.draft;
        interaction::begin_input(self, draft.mode);
        self.draft = draft.text;
        self.draft_cursor = draft.cursor;
        self.reply_quote = draft.quote;
        self.notice = Some(
            if saved.submitted {
                "上次发送结果未知，请先检查聊天记录，避免重复发送"
            } else {
                "已恢复上次输入，请检查后再发送"
            }
            .into(),
        );
        self.notice_error = saved.submitted;
        if let InputMode::Edit(message) = self.input_mode {
            self.track_recovered_edit(saved.key, message);
        } else {
            self.hold_local_draft(saved.key, saved.submitted);
        }
        self.sync.recovery.changed(Instant::now());
        true
    }

    pub(crate) fn discard_checkpoint(&mut self) {
        if self.has_overlay() {
            return;
        }
        if let Some(index) = self.checkpoint_index() {
            self.sync.recovery.recovered.remove(index);
            self.sync.recovery.changed(Instant::now());
            self.notice = Some("已丢弃一份本地恢复备份，当前输入未修改".into());
            self.notice_error = false;
        }
    }
}
