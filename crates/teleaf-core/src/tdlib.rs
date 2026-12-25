//! Minimal TDLib JSON bridge. Only one worker calls `td_receive`, preserving update order.

use crate::host::{NoopWaker, WakeHandle};
use std::ffi::{CStr, CString, c_char, c_double, c_int};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(not(feature = "tdlib-static"))]
use libloading::Library;
use serde_json::{Value, json};

type CreateClientId = unsafe extern "C" fn() -> c_int;
type Send = unsafe extern "C" fn(c_int, *const c_char);
type Receive = unsafe extern "C" fn(c_double) -> *const c_char;
type Execute = unsafe extern "C" fn(*const c_char) -> *const c_char;

// Static hosts supply these symbols at final link time (e.g. an iOS framework).
#[cfg(feature = "tdlib-static")]
unsafe extern "C" {
    fn td_create_client_id() -> c_int;
    fn td_send(client_id: c_int, request: *const c_char);
    fn td_receive(timeout: c_double) -> *const c_char;
    fn td_execute(request: *const c_char) -> *const c_char;
}

struct TdJson {
    #[cfg(not(feature = "tdlib-static"))]
    _library: Library,
    client_id: c_int,
    path: PathBuf,
    version: String,
    send: Send,
    receive: Receive,
}

impl TdJson {
    fn load() -> Result<Self, String> {
        let path = library_path();
        // SAFETY: The library is held for the lifetime of all copied symbols.
        #[cfg(not(feature = "tdlib-static"))]
        let library = unsafe { load_library(&path) }.map_err(|error| {
            format!(
                "无法加载 TDLib（{}）：{error}；预编译版请重新安装完整包，源码版运行 python3 scripts/install-tdlib.py，或设置 TDLIB_PATH",
                path.display()
            )
        })?;
        // SAFETY: These signatures are defined by TDLib's td_json_client.h C interface.
        #[cfg(not(feature = "tdlib-static"))]
        let (create, send, receive, execute) = unsafe {
            let create = *library
                .get::<CreateClientId>(b"td_create_client_id\0")
                .map_err(|error| format!("TDLib 缺少 td_create_client_id：{error}"))?;
            let send = *library
                .get::<Send>(b"td_send\0")
                .map_err(|error| format!("TDLib 缺少 td_send：{error}"))?;
            let receive = *library
                .get::<Receive>(b"td_receive\0")
                .map_err(|error| format!("TDLib 缺少 td_receive：{error}"))?;
            let execute = *library
                .get::<Execute>(b"td_execute\0")
                .map_err(|error| format!("TDLib 缺少 td_execute：{error}"))?;
            (create, send, receive, execute)
        };
        #[cfg(feature = "tdlib-static")]
        let (create, send, receive, execute): (CreateClientId, Send, Receive, Execute) =
            (td_create_client_id, td_send, td_receive, td_execute);
        // TDLib logs to stderr by default, which corrupts the alternate-screen UI.
        // Configure logging before creating the client, as in TDLib's JSON example.
        let log_request = c"{\"@type\":\"setLogVerbosityLevel\",\"new_verbosity_level\":0}";
        // SAFETY: `execute` is a valid symbol and the static request is NUL-terminated.
        let log_response = unsafe { execute(log_request.as_ptr()) };
        if log_response.is_null() {
            return Err("TDLib 未能关闭终端日志".into());
        }
        // SAFETY: TDLib keeps this response valid until its next execute/receive call.
        let log_response = unsafe { CStr::from_ptr(log_response) };
        let log_response: Value = serde_json::from_slice(log_response.to_bytes())
            .map_err(|error| format!("TDLib 日志配置返回无效 JSON：{error}"))?;
        if log_response.get("@type").and_then(Value::as_str) != Some("ok") {
            return Err(format!("TDLib 未能关闭终端日志：{log_response}"));
        }
        let version_request = c"{\"@type\":\"getOption\",\"name\":\"version\"}";
        // SAFETY: The static request is NUL-terminated and the symbol is valid.
        let version_response = unsafe { execute(version_request.as_ptr()) };
        if version_response.is_null() {
            return Err("TDLib 未返回版本号".into());
        }
        // SAFETY: Copy the returned value before another TDLib call invalidates it.
        let version_response = unsafe { CStr::from_ptr(version_response) };
        let version_response: Value = serde_json::from_slice(version_response.to_bytes())
            .map_err(|error| format!("TDLib 版本信息不是有效 JSON：{error}"))?;
        let version = version_response
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("TDLib 未返回版本号：{version_response}"))?
            .to_owned();
        // SAFETY: `create` is a valid loaded function pointer with no arguments.
        let client_id = unsafe { create() };
        let client = Self {
            #[cfg(not(feature = "tdlib-static"))]
            _library: library,
            client_id,
            path,
            version,
            send,
            receive,
        };
        // A new TDLib client emits no authorization updates before its first request.
        client.send(&json!({"@type": "getOption", "name": "version"}))?;
        Ok(client)
    }

    fn send(&self, value: &Value) -> Result<(), String> {
        let payload = CString::new(value.to_string())
            .map_err(|_| "TDLib 请求含有非法 NUL 字符".to_owned())?;
        // SAFETY: The payload remains valid for the duration of `td_send`, which copies it.
        unsafe { (self.send)(self.client_id, payload.as_ptr()) };
        Ok(())
    }

    fn receive(&self, wait: Duration) -> Result<Option<Value>, String> {
        // SAFETY: This worker is the only thread calling `td_receive`. The returned
        // pointer is copied before the next call, as required by TDLib.
        let result = unsafe { (self.receive)(wait.as_secs_f64()) };
        if result.is_null() {
            return Ok(None);
        }
        // SAFETY: TDLib returns a NUL-terminated JSON string valid until next receive.
        let bytes = unsafe { CStr::from_ptr(result) }.to_bytes();
        client_payload(bytes, self.client_id)
    }
}
fn client_payload(bytes: &[u8], id: c_int) -> Result<Option<Value>, String> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("TDLib 返回无效 JSON：{e}"))?;
    Ok((value.get("@client_id").and_then(Value::as_i64) == Some(i64::from(id))).then_some(value))
}

#[cfg(not(feature = "tdlib-static"))]
unsafe fn load_library(path: &std::path::Path) -> Result<Library, libloading::Error> {
    #[cfg(windows)]
    if let Ok(absolute) = path.canonicalize() {
        // SAFETY: Dependency lookup includes the DLL's own directory and standard
        // loader locations, so bundled OpenSSL/zlib do not depend on the user's cwd.
        return unsafe {
            libloading::os::windows::Library::load_with_flags(
                absolute,
                libloading::os::windows::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
                    | libloading::os::windows::LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
            .map(Into::into)
        };
    }
    // SAFETY: Caller keeps the library alive while using its symbols.
    unsafe { Library::new(path) }
}

#[cfg(feature = "tdlib-static")]
pub fn runtime_info() -> Result<(String, PathBuf), String> {
    runtime_version(td_execute, library_path())
}

#[cfg(not(feature = "tdlib-static"))]
pub fn runtime_info() -> Result<(String, PathBuf), String> {
    let path = library_path();
    // SAFETY: The handle is retained until all symbol calls and JSON copies finish.
    let library = unsafe { load_library(&path) }
        .map_err(|error| format!("无法加载 TDLib（{}）：{error}", path.display()))?;
    // SAFETY: Validate the expected TDLib C API without creating a client or database.
    unsafe {
        for symbol in [
            b"td_create_client_id\0".as_slice(),
            b"td_send\0",
            b"td_receive\0",
        ] {
            library
                .get::<*const ()>(symbol)
                .map_err(|e| e.to_string())?;
        }
        let execute = library
            .get::<Execute>(b"td_execute\0")
            .map_err(|e| e.to_string())?;
        runtime_version(*execute, path)
    }
}

fn runtime_version(execute: Execute, path: PathBuf) -> Result<(String, PathBuf), String> {
    // SAFETY: The linked or loaded function uses TDLib's C ABI and the request is NUL-terminated.
    let result = unsafe { execute(c"{\"@type\":\"getOption\",\"name\":\"version\"}".as_ptr()) };
    if result.is_null() {
        return Err("TDLib 未返回版本号".into());
    }
    // SAFETY: Copy the JSON before the next call can invalidate the result.
    let bytes = unsafe { CStr::from_ptr(result) }.to_bytes();
    let value: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let version = value["value"].as_str().ok_or("TDLib 未返回版本号")?;
    Ok((version.into(), path))
}

#[cfg(feature = "tdlib-static")]
fn library_path() -> PathBuf {
    PathBuf::from("<static>")
}

#[cfg(not(feature = "tdlib-static"))]
fn library_path() -> PathBuf {
    if let Some(path) = std::env::var_os("TDLIB_PATH").filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let name = if cfg!(target_os = "macos") {
        "libtdjson.dylib"
    } else if cfg!(target_os = "windows") {
        "tdjson.dll"
    } else {
        "libtdjson.so"
    };
    let executable_dir = std::env::current_exe()
        .ok()
        .map(|path| path.canonicalize().unwrap_or(path))
        .and_then(|path| path.parent().map(std::path::Path::to_owned));
    if let Some(dir) = executable_dir {
        let bundled = dir.join("tdlib").join(name);
        if bundled.is_file() {
            return bundled;
        }
        #[cfg(target_os = "android")]
        if dir.join(name).is_file() {
            return dir.join(name);
        }
    }
    // Android's linker resolves a bare soname in the app namespace, even
    // when the APK maps the library directly without extracting a file.
    #[cfg(not(target_os = "android"))]
    {
        // scripts/install-tdlib.py installs relative to the workspace, not this crate.
        let project_install = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("teleaf-core lives under crates/")
            .join("target")
            .join("tdlib")
            .join(name);
        if project_install.is_file() {
            return project_install;
        }
    }
    PathBuf::from(name)
}

pub enum TdEvent {
    Connected { version: String, path: PathBuf },
    Error(String),
    Update(Value),
}

pub enum TdCommand {
    Request(Value),
    Shutdown,
}

pub(crate) struct EventSender {
    tx: SyncSender<TdEvent>,
    waker: Arc<dyn WakeHandle>,
}

impl EventSender {
    pub(crate) fn new(tx: SyncSender<TdEvent>, waker: Arc<dyn WakeHandle>) -> Self {
        Self { tx, waker }
    }

    pub(crate) fn send(&self, event: TdEvent) -> Result<(), mpsc::SendError<TdEvent>> {
        self.tx.send(event)?;
        self.waker.wake();
        Ok(())
    }
}

pub struct TdWorker {
    pub events: Receiver<TdEvent>,
    commands: Arc<SyncSender<TdCommand>>,
    aborted: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl TdWorker {
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_pair() -> (Self, Receiver<TdCommand>) {
        let (commands, requests) = mpsc::sync_channel(128);
        let (_, events) = mpsc::sync_channel(1);
        (
            Self {
                events,
                commands: Arc::new(commands),
                aborted: Default::default(),
                join: None,
            },
            requests,
        )
    }

    pub fn spawn_demo() -> Self {
        Self::spawn_demo_with_waker(Arc::new(NoopWaker))
    }

    pub fn spawn_demo_with_waker(waker: Arc<dyn WakeHandle>) -> Self {
        let (tx, events) = mpsc::sync_channel(64);
        let event_sender = EventSender::new(tx, waker);
        let (commands, receiver) = mpsc::sync_channel(128);
        let join = thread::spawn(move || crate::demo::serve_events(event_sender, receiver));
        Self {
            events,
            commands: Arc::new(commands),
            aborted: Default::default(),
            join: Some(join),
        }
    }

    pub fn spawn() -> Self {
        Self::spawn_with_waker(Arc::new(NoopWaker))
    }

    pub fn spawn_with_waker(waker: Arc<dyn WakeHandle>) -> Self {
        // Backpressure caps memory use if the UI falls behind incoming updates.
        let (tx, events) = mpsc::sync_channel(64);
        let event_sender = EventSender::new(tx, waker);
        let (commands, command_receiver) = mpsc::sync_channel(128);
        let commands = Arc::new(commands);
        let stop_sender = Arc::downgrade(&commands);
        let aborted = Arc::new(AtomicBool::new(false));
        let abort = aborted.clone();
        let join = thread::spawn(move || {
            let client = match TdJson::load() {
                Ok(client) => client,
                Err(error) => {
                    let _ = event_sender.send(TdEvent::Error(error));
                    return;
                }
            };
            // Recent TDLib reads this option when opening its database.
            let _ = client.send(&crate::config::tdlib_boolean_option(
                "use_storage_optimizer",
            ));
            let _ = event_sender.send(TdEvent::Connected {
                version: client.version.clone(),
                path: client.path.clone(),
            });
            drive_client(
                &event_sender,
                command_receiver,
                stop_sender,
                &abort,
                |request| client.send(request),
                |wait| client.receive(wait),
            );
        });

        Self {
            events,
            commands,
            aborted,
            join: Some(join),
        }
    }

    pub fn request(&self, value: Value) -> Result<(), String> {
        self.commands
            .try_send(TdCommand::Request(value))
            .map_err(|error| match error {
                TrySendError::Full(_) => "TDLib 请求队列已满；请稍后重试".to_owned(),
                TrySendError::Disconnected(_) => "TDLib 工作线程已停止".to_owned(),
            })
    }

    pub fn shutdown(mut self) {
        self.finish();
    }
    pub(crate) fn finish(&mut self) {
        self.stop();
    }
    fn stop(&mut self) {
        // Unblock both a full events queue and an idle command receiver.
        self.events = mpsc::channel().1;
        let _ = self.commands.try_send(TdCommand::Shutdown);
        self.commands = Arc::new(mpsc::sync_channel(0).0);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for TdWorker {
    fn drop(&mut self) {
        if self.join.is_some() {
            self.aborted.store(true, Ordering::Release);
            self.stop();
        }
    }
}

// TDLib permits td_send from any thread, but td_receive must have a single
// owner. Keep both bounded channels and never serialize JSON on the UI thread.
// The scope also keeps the loaded library alive until both halves have stopped.
fn drive_client(
    events: &EventSender,
    commands: Receiver<TdCommand>,
    stop_sender: std::sync::Weak<SyncSender<TdCommand>>,
    abort: &AtomicBool,
    send: impl Fn(&Value) -> Result<(), String> + Sync,
    mut receive: impl FnMut(Duration) -> Result<Option<Value>, String>,
) {
    const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
    let closing = std::sync::OnceLock::new();
    let closed = AtomicBool::new(false);
    let close = || {
        closing.get_or_init(|| Instant::now() + CLOSE_TIMEOUT);
        let _ = send(&json!({"@type":"close"}));
    };
    thread::scope(|scope| {
        let closed = &closed;
        let send = &send;
        let run = move || {
            // Shutdown is queued *after* accepted requests. If the queue was
            // full, dropping its last sender gives the same FIFO drain.
            while let Ok(TdCommand::Request(value)) = commands.recv() {
                if abort.load(Ordering::Acquire) || closed.load(Ordering::Acquire) {
                    break;
                }
                if let Err(error) = send(&value) {
                    let _ = events.send(TdEvent::Error(error));
                }
            }
            if !closed.load(Ordering::Acquire) {
                close();
            }
        };
        if let Err(error) = thread::Builder::new()
            .name("td-send".into())
            .spawn_scoped(scope, run)
        {
            let _ = events.send(TdEvent::Error(format!("无法启动 TDLib 发送线程：{error}")));
            close();
        }
        loop {
            // close itself normally wakes td_receive. Bound the wait even if
            // the client fails to acknowledge close; no per-command polling.
            let wait = closing.get().map_or(CLOSE_TIMEOUT, |end| {
                end.saturating_duration_since(Instant::now())
            });
            if wait.is_zero() {
                break;
            }
            let event = match receive(wait) {
                Ok(Some(value)) => TdEvent::Update(value),
                Ok(None) => continue,
                Err(error) => TdEvent::Error(error),
            };
            let done = matches!(&event, TdEvent::Update(v)
                if v.pointer("/authorization_state/@type").and_then(Value::as_str)
                    == Some("authorizationStateClosed"));
            if done {
                closed.store(true, Ordering::Release);
                // TDLib can close itself (logout). Wake an idle sender, but
                // never keep the channel alive if stop() found a full queue.
                if let Some(tx) = stop_sender.upgrade() {
                    let _ = tx.try_send(TdCommand::Shutdown);
                }
            }
            if closing.get().is_none() {
                let _ = events.send(event);
            }
            if done {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed_update() -> Value {
        json!({"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateClosed"}})
    }

    #[test]
    fn commands_wake_independently_and_logout_stops_both_halves() {
        let (tx, rx) = mpsc::sync_channel(1);
        let (cmd, commands) = mpsc::sync_channel(4);
        let cmd = Arc::new(cmd);
        let weak = Arc::downgrade(&cmd);
        let (out, sent) = mpsc::channel();
        let (input, updates) = mpsc::channel();
        let (start, waiting) = mpsc::channel();
        let join = thread::spawn(move || {
            drive_client(
                &EventSender::new(tx, Arc::new(NoopWaker)),
                commands,
                weak,
                &AtomicBool::new(false),
                |v| {
                    out.send(v.clone()).unwrap();
                    Ok(())
                },
                |wait| {
                    start.send(()).unwrap();
                    Ok(updates.recv_timeout(wait).ok())
                },
            );
        });
        let limit = Duration::from_secs(3);
        waiting.recv_timeout(limit).unwrap();
        // No response can arrive until the sender progresses. Also verify
        // backpressure on events does not reorder commands or updates.
        for n in 0..3 {
            input.send(json!(n)).unwrap();
        }
        waiting.recv_timeout(limit).unwrap();
        for n in 10..14 {
            cmd.try_send(TdCommand::Request(json!(n))).unwrap();
        }
        for n in 10..14 {
            assert_eq!(sent.recv_timeout(limit).unwrap(), json!(n));
        }
        input.send(closed_update()).unwrap();
        for expected in [json!(0), json!(1), json!(2), closed_update()] {
            assert!(matches!(rx.recv_timeout(limit), Ok(TdEvent::Update(v)) if v == expected));
        }
        assert!(matches!(
            rx.recv_timeout(limit),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        join.join().unwrap();
        assert!(cmd.try_send(TdCommand::Shutdown).is_err());
        assert!(sent.try_recv().is_err(), "no second close after logout");
    }

    #[test]
    fn full_queues_drain_only_on_graceful_stop_before_close() {
        for abort in [false, true] {
            let (tx, rx) = mpsc::sync_channel(1);
            tx.try_send(TdEvent::Update(Value::Null)).unwrap();
            drop(rx);
            let (cmd, commands) = mpsc::sync_channel(4);
            let cmd = Arc::new(cmd);
            for n in 0..4 {
                cmd.try_send(TdCommand::Request(json!(n))).unwrap();
            }
            assert!(matches!(
                cmd.try_send(TdCommand::Shutdown),
                Err(TrySendError::Full(_))
            ));
            let weak = Arc::downgrade(&cmd);
            drop(cmd);
            let (out, sent) = mpsc::channel();
            let (ack, closed) = mpsc::channel();
            drive_client(
                &EventSender::new(tx, Arc::new(NoopWaker)),
                commands,
                weak,
                &AtomicBool::new(abort),
                |v| {
                    out.send(v.clone()).unwrap();
                    if v["@type"] == "close" {
                        ack.send(()).unwrap();
                    }
                    Ok(())
                },
                |wait| {
                    closed.recv_timeout(wait).unwrap();
                    Ok(Some(closed_update()))
                },
            );
            let mut expected = if abort {
                vec![]
            } else {
                (0..4).map(Value::from).collect()
            };
            expected.push(json!({"@type":"close"}));
            assert_eq!(sent.try_iter().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn every_published_event_wakes_but_failed_sends_do_not() {
        struct Count(std::sync::atomic::AtomicUsize);
        impl WakeHandle for Count {
            fn wake(&self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let count = Arc::new(Count(Default::default()));
        let (tx, rx) = mpsc::sync_channel(3);
        let sender = EventSender::new(tx, count.clone());
        sender
            .send(TdEvent::Connected {
                version: String::new(),
                path: PathBuf::new(),
            })
            .unwrap();
        sender.send(TdEvent::Update(Value::Null)).unwrap();
        sender.send(TdEvent::Error(String::new())).unwrap();
        drop(rx);
        assert!(sender.send(TdEvent::Update(Value::Null)).is_err());
        assert_eq!(count.0.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn receive_isolates_restarted_clients_and_recovers_after_bad_json() {
        assert!(client_payload(b"{", 2).is_err());
        for id in [json!(1), Value::Null, json!(2)] {
            let v =
                json!({"@client_id":id,"authorization_state":{"@type":"authorizationStateClosed"}});
            assert_eq!(
                client_payload(v.to_string().as_bytes(), 2)
                    .unwrap()
                    .is_some(),
                id == 2
            );
        }
    }
}
