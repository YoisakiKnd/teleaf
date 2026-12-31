use super::icon::{Icon, icon_sized};
use crate::{bridge::CoreBridge as Bridge, theme::*};
use nsh_core::prelude::*;
use teleaf_core::{
    Command, CoreDelta as D,
    store::{Chat, Sender, Store, UserStatus, unix_now},
};

#[derive(Clone, Copy)]
pub struct Visible {
    pub chats: Signal<Vec<i32>>,
    pub senders: Signal<Vec<i32>>,
    pub popup: Signal<Vec<i32>>,
}

pub fn track(b: Bridge, show_room: Memo<bool>) {
    let visible = Visible {
        chats: signal(vec![]),
        senders: signal(vec![]),
        popup: signal(vec![]),
    };
    provide_context(visible);
    let active = computed(move || {
        b.read(D::ACTIVE_CHAT | D::CHAT_LIST, |s| {
            Some(s.store.chat_avatar(s.store.active_chat?)?.file_id)
        })
    });
    effect(move || {
        if b.tiles_paused.get() {
            return;
        }
        let mut ids = visible.chats.get();
        if show_room.get() {
            if let Some(id) = active.get() {
                ids.insert(0, id);
            }
            ids.extend(visible.senders.get());
            ids.extend(visible.popup.get());
        }
        b.dispatch(Command::ReportVisibleAvatars(ids));
    });
}

pub fn peer(sender: Option<Sender>) -> i64 {
    match sender {
        Some(Sender::Chat(id) | Sender::User(id)) => id,
        None => 0,
    }
}

pub fn chat(b: Bridge, s: &Store, c: &Chat, size: f32, bg: AdaptiveColor) -> View {
    let online = matches!(s.chat_status(c), UserStatus::Online { expires } if expires > unix_now());
    chat_face(
        b,
        c.id,
        &c.title,
        c.avatar.as_ref().map(|a| a.file_id),
        online,
        size,
        bg,
    )
}

pub fn chat_face(
    b: Bridge,
    id: i64,
    title: &str,
    file: Option<i32>,
    online: bool,
    size: f32,
    bg: AdaptiveColor,
) -> View {
    let circle = face(b, id, title, file, size);
    if !online {
        return circle;
    }
    let dot = (size * 0.27).clamp(10., 13.);
    view()
        .w(px(size))
        .h(px(size))
        .flex_none()
        .child(circle)
        .child(
            view()
                .absolute()
                .bottom(px(0.))
                .right(px(0.))
                .w(px(dot))
                .h(px(dot))
                .rounded_full()
                .border(px(2.))
                .border_color(bg)
                .bg(ONLINE)
                .test_id(&format!("online-{id}")),
        )
}

pub fn face(b: Bridge, id: i64, title: &str, file: Option<i32>, size: f32) -> View {
    let saved = matches!(
        title,
        "收藏夹" | "Saved Messages" | "收藏夹 (Saved Messages)"
    );
    let color = if saved {
        BRAND
    } else {
        PEER_COLORS[id.unsigned_abs() as usize % 7]
    };
    let circle = view()
        .w(px(size))
        .h(px(size))
        .flex_none()
        .rounded_full()
        .overflow_hidden()
        .bg(color)
        .items_center()
        .justify_center();
    if saved {
        return circle.child(icon_sized(Icon::Bookmark, size * 0.46, ON_BRAND));
    }
    let initial = initials(title);
    let fallback = move || {
        text(initial.clone())
            .text_color(AVATAR_INK)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px((size * 0.40).round()))
            .test_id(&format!("initial-{id}"))
    };
    let Some(file) = file else {
        return circle.child(fallback());
    };
    // Bind after the parent releases its state read. Only a transition in
    // this file's availability should clone or release its pixel buffer.
    circle.child(
        when(
            move || b.avatar_ready(file),
            move || {
                b.avatar(file).map(|src| {
                    image(src)
                        .object_fit(nsh_core::ResizeMode::Cover)
                        .rounded_full()
                        .w_full()
                        .h_full()
                        .test_id(&format!("avatar-{file}"))
                })
            },
        )
        .otherwise(fallback),
    )
}

fn initials(title: &str) -> String {
    let trimmed = title.trim();
    let mut words = trimmed.split_whitespace();
    let Some(first) = words.next() else {
        return "?".into();
    };
    let Some(first_ch) = first.chars().next() else {
        return "?".into();
    };
    if first_ch.is_ascii_alphabetic()
        && let Some(second_ch) = words.next().and_then(|w| w.chars().next())
        && second_ch.is_ascii_alphabetic()
    {
        return format!(
            "{}{}",
            first_ch.to_ascii_uppercase(),
            second_ch.to_ascii_uppercase()
        );
    }
    first_ch.to_uppercase().to_string()
}
