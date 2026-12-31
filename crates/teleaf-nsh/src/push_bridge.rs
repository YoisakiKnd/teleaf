//! APNs (iOS) and FCM (Android) offline push host bridge.
//!
//! Platform hosts forward device tokens, opaque encrypted push payloads, and
//! notification-tap chat IDs through a bounded channel so callbacks never block
//! the OS main thread or retain unbounded payloads.
use std::sync::OnceLock;
use teleaf_core::{Command, PushDeviceToken};

pub const PUSH_INBOX_CAPACITY: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushEvent {
    ApnsToken { token: String, sandbox: bool },
    FcmToken(String),
    Payload(String),
    OpenChat(i64),
}

impl PushEvent {
    pub fn into_command(self) -> Option<Command> {
        match self {
            Self::ApnsToken { token, sandbox } => {
                let token = token.trim().to_owned();
                (!token.is_empty()).then_some(Command::RegisterPushDevice(PushDeviceToken::Apns {
                    device_token: token,
                    is_sandbox: sandbox,
                }))
            }
            Self::FcmToken(token) => {
                let token = token.trim().to_owned();
                (!token.is_empty())
                    .then_some(Command::RegisterPushDevice(PushDeviceToken::Fcm { token }))
            }
            Self::Payload(payload) => {
                (!payload.trim().is_empty()).then_some(Command::ProcessPushNotification(payload))
            }
            Self::OpenChat(chat_id) => (chat_id != 0).then_some(Command::SelectChat(chat_id)),
        }
    }
}

struct PushHub {
    tx: async_channel::Sender<PushEvent>,
    rx: async_channel::Receiver<PushEvent>,
}

static PUSH_HUB: OnceLock<PushHub> = OnceLock::new();

fn hub() -> &'static PushHub {
    PUSH_HUB.get_or_init(|| {
        let (tx, rx) = async_channel::bounded(PUSH_INBOX_CAPACITY);
        PushHub { tx, rx }
    })
}

pub(crate) fn receiver() -> async_channel::Receiver<PushEvent> {
    hub().rx.clone()
}

/// Called by iOS `AppDelegate` (`didRegisterForRemoteNotificationsWithDeviceToken`).
pub fn deliver_apns_token(token: impl Into<String>, sandbox: bool) -> bool {
    let token = token.into();
    if token.trim().is_empty() {
        return false;
    }
    hub()
        .tx
        .try_send(PushEvent::ApnsToken { token, sandbox })
        .is_ok()
}

/// Called by Android `FirebaseMessagingService.onNewToken`.
pub fn deliver_fcm_token(token: impl Into<String>) -> bool {
    let token = token.into();
    if token.trim().is_empty() {
        return false;
    }
    hub().tx.try_send(PushEvent::FcmToken(token)).is_ok()
}

/// Called by iOS Notification Service Extension / Android `onMessageReceived`.
pub fn deliver_push_payload(payload: impl Into<String>) -> bool {
    let payload = payload.into();
    if payload.trim().is_empty() || payload.len() > 64 * 1024 {
        return false;
    }
    hub().tx.try_send(PushEvent::Payload(payload)).is_ok()
}

/// Called when the user taps an OS notification for `chat_id`.
pub fn deliver_notification_tap(chat_id: i64) -> bool {
    chat_id != 0 && hub().tx.try_send(PushEvent::OpenChat(chat_id)).is_ok()
}

/// C ABI entry points for iOS Swift/Obj-C host apps.
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn teleaf_ios_register_apns_token(
    token_ptr: *const std::ffi::c_char,
    sandbox: bool,
) -> bool {
    if token_ptr.is_null() {
        return false;
    }
    // SAFETY: Caller passes a valid NUL-terminated UTF-8 device token string.
    let Ok(token) = unsafe { std::ffi::CStr::from_ptr(token_ptr) }.to_str() else {
        return false;
    };
    deliver_apns_token(token, sandbox)
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn teleaf_ios_process_push_payload(
    payload_ptr: *const std::ffi::c_char,
) -> bool {
    if payload_ptr.is_null() {
        return false;
    }
    // SAFETY: Caller passes a valid NUL-terminated UTF-8 JSON push payload.
    let Ok(payload) = unsafe { std::ffi::CStr::from_ptr(payload_ptr) }.to_str() else {
        return false;
    };
    deliver_push_payload(payload)
}

#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
pub extern "C" fn teleaf_ios_open_notification_chat(chat_id: i64) -> bool {
    deliver_notification_tap(chat_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_events_map_to_core_commands_and_reject_invalid_payloads() {
        assert!(matches!(
            PushEvent::ApnsToken {
                token: "deadbeef".into(),
                sandbox: true
            }
            .into_command(),
            Some(Command::RegisterPushDevice(PushDeviceToken::Apns {
                device_token,
                is_sandbox: true,
            })) if device_token == "deadbeef"
        ));
        assert!(matches!(
            PushEvent::FcmToken("fcm-token-1".into()).into_command(),
            Some(Command::RegisterPushDevice(PushDeviceToken::Fcm { token })) if token == "fcm-token-1"
        ));
        assert!(matches!(
            PushEvent::Payload(r#"{"p":"opaque"}"#.into()).into_command(),
            Some(Command::ProcessPushNotification(payload)) if payload == r#"{"p":"opaque"}"#
        ));
        assert!(matches!(
            PushEvent::OpenChat(42).into_command(),
            Some(Command::SelectChat(42))
        ));
        assert!(!deliver_apns_token("   ", false));
        assert!(!deliver_fcm_token(""));
        assert!(!deliver_push_payload("x".repeat(65 * 1024)));
        assert!(!deliver_notification_tap(0));
    }
}
