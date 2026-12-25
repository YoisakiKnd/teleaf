//! Repair an interrupted history read or catch up from the pre-disconnect
//! edge. No timer, network-type changes, chat reopening or outbox replay.
use super::{CoreState, Response, TdWorker, actions, send_request, tag, transient_failure};
use crate::store::Sending;
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime};

const LONG_PAUSE: Duration = Duration::from_secs(300);
const MAX_PAGES: u8 = 3;

// Instant doesn't include suspend on every platform. Wall time is only a
// hint to perform a bounded, read-only refresh, never a request timeout.
#[derive(Clone, Copy)]
struct Stamp(Instant, SystemTime);
impl Stamp {
    fn elapsed(self, now: Self) -> bool {
        now.0.saturating_duration_since(self.0) >= LONG_PAUSE
            || now.1.duration_since(self.1).is_ok_and(|d| d >= LONG_PAUSE)
    }
}

#[derive(Default)]
pub(super) struct Resume {
    tick: Option<Stamp>,
    hidden: Option<(Stamp, i64)>,
    // Retain only a cursor for failed or in-flight normal history requests.
    history_from: Option<i64>,
    fill_after: Option<i64>,
    fill_pages: u8,
    blocked: bool,
    pub(super) due: bool,
    cursor: Option<i64>,
    pages: u8,
    pending: Option<String>,
    stale: bool,
}

impl Resume {
    pub(super) fn history_started(&mut self, from: i64) {
        self.fill_after = None;
        self.fill_pages = if from == 0 { MAX_PAGES } else { 0 };
        self.history_from = Some(from);
        self.blocked = false;
        self.pending = None;
        if from == 0 {
            self.cursor = None;
        }
    }

    pub(super) fn history_finished(&mut self, value: &Value) {
        self.fill_after = if self.fill_pages > 0
            && value["@type"] == "messages"
            && value["messages"]
                .as_array()
                .is_some_and(|rows| !rows.is_empty())
        {
            self.history_from
        } else {
            None
        };
        if value["@type"] == "error" {
            if transient_failure(value) {
                return;
            }
            self.blocked = true;
        }
        if self.history_from.take() == Some(0) || self.blocked {
            self.due = false;
            self.cursor = None;
        }
    }

    fn interrupt(&mut self, from: i64) {
        self.cursor.get_or_insert(from);
        // Keep accepting the outstanding generation until its replacement is
        // actually issued. In particular, honor a queued 403 or flood wait.
        self.pages = 0;
        self.due = true;
    }
}

impl CoreState {
    fn history_edge(&self) -> i64 {
        self.store
            .messages
            .iter()
            .rev()
            .find(|m| m.id > 0 && matches!(m.info.sending, Sending::Sent))
            .map_or(0, |m| m.id)
    }

    pub(super) fn history_connection(&mut self, online: bool, previous: Option<bool>) {
        if self.demo || self.store.active_chat.is_none() {
            return;
        }
        if !online
            || previous == Some(false)
            || self.sync.resume.history_from.is_some() && !self.history_loading
        {
            let edge = self.history_edge();
            self.sync.resume.interrupt(edge);
        }
    }

    pub(crate) fn history_focus(&mut self, focused: bool, now: Instant) {
        if self.demo || self.store.active_chat.is_none() {
            return;
        }
        let stamp = Stamp(now, SystemTime::now());
        if !focused {
            self.sync.resume.hidden = Some((stamp, self.history_edge()));
            return;
        }
        if let Some((lost, edge)) = self.sync.resume.hidden.take()
            && lost.elapsed(stamp)
        {
            self.sync.resume.interrupt(edge);
        }
        if self.sync.resume.due {
            self.host.waker().wake();
        }
    }

    pub(crate) fn observe_history_pause(&mut self, now: Instant) {
        if self.demo || self.store.active_chat.is_none() {
            return;
        }
        let stamp = Stamp(now, SystemTime::now());
        if self
            .sync
            .resume
            .tick
            .replace(stamp)
            .is_some_and(|last| last.elapsed(stamp))
        {
            let edge = self
                .sync
                .resume
                .hidden
                .map_or_else(|| self.history_edge(), |(_, id)| id);
            self.sync.resume.interrupt(edge);
            if self.sync.read.deadline.is_some() {
                self.restart_viewport_stability(now);
            }
        }
    }

    /// TDLib can return only the cached last message on a cold open. A
    /// bottom-aligned list that doesn't scroll may never fire its top edge.
    /// Only advance after draining updates, with the ordinary history tags.
    pub(crate) fn fill_initial_history(&mut self, worker: &TdWorker) -> bool {
        if self.sync.resume.fill_after.is_none()
            || self.history_loading
            || self.sync.draining
            || self.sync.online == Some(false)
            || self.auth.state != "authorizationStateReady"
        {
            return false;
        }
        let Some(previous) = self.sync.resume.fill_after.take() else {
            return false;
        };
        let remaining = self.sync.resume.fill_pages;
        if self.demo
            || self.show_search
            || self.store.context_window
            || self.sync.jump.is_some()
            || self.sync.unread_context.is_some()
            || remaining == 0
        {
            return false;
        }
        let Some(oldest) = self.store.oldest_message_id().filter(|id| *id > 0) else {
            return false;
        };
        if previous == 0 {
            // An updateNewMessage may already have inserted the only row
            // in this first response. That's not proof we reached the start.
            self.store.history_exhausted = false;
        } else if oldest >= previous {
            return false;
        }
        if self.store.messages.len() >= 50 {
            return false;
        }
        let Some(request) = self.load_older() else {
            return false;
        };
        self.sync.resume.fill_pages = remaining - 1;
        send_request(self, worker, request);
        true
    }

    /// Only run after draining queued TDLib updates. In particular a late
    /// success, flood wait or scope change must win over a Ready notification.
    pub(crate) fn resume_history(&mut self, worker: &TdWorker) -> bool {
        if !self.sync.resume.due
            || self.demo
            || !self.window_focused
            || self.sync.online != Some(true)
            || self.auth.state != "authorizationStateReady"
            || self.show_search
            || self.sync.jump.is_some()
        {
            return false;
        }
        let Some(chat) = self.store.active_chat else {
            return false;
        };
        self.sync.resume.due = false;
        if self.sync.resume.blocked {
            return false;
        }
        if self.sync.unread_context.is_some() {
            self.sync.resume.cursor = None;
            self.cancel_unread_context();
            self.sync.enter_unread = true;
            if let Some(request) = self.locate_first_unread() {
                send_request(self, worker, request);
            }
            return true;
        }
        if self.sync.newer.take().is_some() {
            self.sync.resume.cursor = None;
            self.history_loading = false;
            self.load_newer(worker);
            return true;
        }
        let from = self.sync.resume.cursor.unwrap_or_default();
        if let Some(start) = self
            .sync
            .resume
            .history_from
            .or_else(|| (from == 0 && !self.store.context_window).then_some(0))
        {
            let request = if self.store.message_scope.is_some() {
                self.scoped_history_request(chat, start)
            } else {
                self.history_request(chat, start)
            };
            send_request(self, worker, request);
            return true;
        }
        if self.store.context_window || self.history_loading {
            self.sync.resume.cursor = None;
            return false;
        }
        let mut request = self.store.message_scope.map_or_else(
            || actions::history(chat, from),
            |scope| actions::scoped_history(chat, scope, from),
        );
        request["offset"] = json!(-50);
        request["@extra"] = json!(format!("catchup:{chat}"));
        let extra = tag(&mut request, self.next_sync_generation());
        let resume = &mut self.sync.resume;
        resume.pending = Some(extra);
        resume.stale = false;
        resume.pages += 1;
        !send_request(self, worker, request)
    }

    pub(super) fn invalidate_catchup(&mut self, value: &Value) {
        if self.sync.resume.pending.is_none() || value["chat_id"].as_i64() != self.store.active_chat
        {
            return;
        }
        // A delayed page must not reinsert a deletion or reveal the old
        // content of a message that was edited before it entered our window.
        if (value["@type"] == "updateDeleteMessages" && value["from_cache"] != true)
            || (value["@type"] == "updateMessageContent"
                && value["message_id"]
                    .as_i64()
                    .is_some_and(|id| !self.store.messages.iter().any(|m| m.id == id)))
        {
            self.sync.resume.stale = true;
        }
    }

    pub(super) fn receive_catchup(&mut self, value: &Value, extra: &str) -> Response {
        let r = &mut self.sync.resume;
        if r.pending.as_deref() != Some(extra) {
            return (None, false);
        }
        r.pending = None;
        let Some(messages) = value["messages"]
            .as_array()
            .filter(|_| value["@type"] == "messages")
        else {
            r.blocked = !transient_failure(value);
            if r.blocked {
                r.due = false;
            }
            self.sync_error(value, "无法补齐聊天记录");
            return (None, true);
        };
        if self.store.context_window || self.sync.jump.is_some() {
            return (None, false);
        }
        if r.stale || self.show_search {
            r.due = r.pages < MAX_PAGES;
            return (None, false);
        }
        let from = r.cursor.unwrap_or_default();
        let reading = self.timeline_anchor.is_some()
            || (self.sync.read.initialized && !self.sync.read.at_bottom);
        let (end, added) = self.store.merge_catchup(messages, from, reading);
        let latest = self
            .store
            .active_chat
            .filter(|_| self.store.message_scope.is_none())
            .and_then(|id| self.store.chat(id))
            .map_or(0, |c| c.latest_message_id);
        let tail_ahead = self
            .store
            .messages
            .last()
            .is_some_and(|m| m.id > end && matches!(m.info.sending, Sending::Sent));
        let more = latest > end || tail_ahead || messages.len() >= 50;
        r.due = more && end > from && r.pages < MAX_PAGES && !self.store.context_window;
        r.cursor = r.due.then_some(end);
        if !r.due && more && (latest > end || tail_ahead || self.store.message_scope.is_some()) {
            // Leave larger gaps to the existing forward pager / latest button.
            self.store.context_window = true;
            self.store.forward_gap = tail_ahead.then_some(end);
        }
        if added > 0 {
            if reading {
                self.pending_messages = self.pending_messages.saturating_add(added);
            }
            if self
                .selected_message
                .is_none_or(|id| !self.store.messages.iter().any(|m| m.id == id))
            {
                self.selected_message = self.store.messages.last().map(|m| m.id);
            }
            self.invalidate_timeline();
        }
        (None, added > 0 || self.store.context_window)
    }
}
