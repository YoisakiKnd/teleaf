//! Teleaf's UI-independent TDLib bridge, projections, and request builders.

pub mod accounts;
pub mod actions;
pub use actions::PushDeviceToken;
pub mod animation;
pub mod attachments;
pub mod auth;
pub mod calendar;
pub mod config;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod demo;
pub mod diagnostics;
pub mod host;
pub mod i18n;
pub mod instant_view;
pub mod lock;
pub mod markdown;
pub mod media;
pub mod proxy;
pub mod qr;
pub mod resample;
pub mod staging;
pub mod store;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod tdlib;
pub mod text;

pub mod delta;
pub mod notifications;
pub use delta::CoreDelta;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod calls;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod clipboard;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod completion;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod interaction;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod menu;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod operations;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod parity;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod quick_message;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod security;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod social;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod state;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod stickers;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod sync;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod voice_record;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub use state::*;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
use tdlib::TdWorker;

#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
mod avatars;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod command;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub mod engine;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub use command::Command;
#[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
pub use engine::CoreEngine;
pub use host::{LifecycleEvent, NotifyCommand, PlatformHost, WakeHandle};
