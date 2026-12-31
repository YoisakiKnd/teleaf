use super::*;
use teleaf_core::{
    operations::{Choice, Dialog as Kind},
    store::ChatPeer,
};

mod poll;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Route {
    pub(super) generation: u64,
    pub(super) pack: Option<(i64, bool)>,
}

impl Route {
    pub(super) fn current(s: &CoreState) -> Self {
        Self {
            generation: s.overlay_generation,
            pack: s.sticker_pack(),
        }
    }

    pub(super) fn dismiss(self, b: Bridge) {
        if b.read(D::default(), Self::current) == self {
            dismiss(b, Layer::Choice);
        }
    }
}

// Keep the full question or confirmation target in the scrolling body. The
// single-line sheet header can truncate, especially on a phone.
pub(super) fn header(s: &CoreState) -> Option<(&'static str, bool)> {
    Some(match s.choice.as_ref()?.kind {
        Kind::Poll { .. } => ("投票详情", false),
        Kind::Leave => ("离开会话", true),
        Kind::Join => ("加入会话", true),
        Kind::Invite(_) => ("会话邀请", true),
        Kind::Block(_, _) => ("用户隐私", true),
        Kind::Logout => ("退出登录", true),
        Kind::SharePhoneNumber => ("分享手机号", true),
        _ => return None,
    })
}

fn sheet_body(content: impl IntoElement, actions: View) -> View {
    view()
        .flex_1()
        .gap_3()
        .child(scroll().flex_1().child(content))
        .child(actions.flex_none().justify_end().flex_wrap())
}

fn cancel_choice(b: Bridge, index: usize) -> View {
    let route = use_context::<Route>().expect("choice dialog route");
    button("取消", move || route.dismiss(b)).test_id(&format!("choice-{index}"))
}

pub(super) fn panel(b: Bridge) -> Option<View> {
    // Release the engine borrow before creating the poll's live bindings.
    if b.read(D::default(), |s| {
        s.choice
            .as_ref()
            .is_some_and(|c| matches!(c.kind, Kind::Poll { .. }))
    }) {
        return Some(poll::panel(b));
    }
    let updates = D::OVERLAY | D::ACTIVE_CHAT | D::CHAT_LIST | D::CHAT_INFO | D::AUTH;
    b.read(updates, |s| actions(b, s, s.choice.as_ref()?))
}

fn actions(b: Bridge, s: &CoreState, c: &Choice) -> Option<View> {
    let chat = c.chat.and_then(|id| s.store.chat(id));
    let channel = chat.is_some_and(|chat| chat.is_channel);
    let (label, detail, glyph, danger) = match &c.kind {
        Kind::Mute => return Some(mute(b, s, c)),
        Kind::Leave if channel => ("取消订阅", "将不再接收此频道的消息。", Icon::Alert, true),
        Kind::Leave => (
            "退出群组",
            "退出后可能需要新的邀请才能重新加入。",
            Icon::Alert,
            true,
        ),
        Kind::Join if channel => (
            "订阅频道",
            "订阅后将在会话列表中接收频道更新。",
            Icon::Plus,
            false,
        ),
        Kind::Join => ("加入群组", "请核对要加入的群组。", Icon::Plus, false),
        Kind::Invite(_) => ("接受邀请", "只接受来自可信来源的邀请。", Icon::Link, false),
        Kind::Block(_, true) => (
            "屏蔽用户",
            "对方将无法向你发送私聊消息。",
            Icon::Alert,
            true,
        ),
        Kind::Block(_, false) => (
            "取消屏蔽",
            "对方将可以再次向你发送消息。",
            Icon::User,
            false,
        ),
        Kind::Logout => (
            "退出登录",
            "再次使用此账号时需要重新登录。",
            Icon::Alert,
            true,
        ),
        Kind::SharePhoneNumber => (
            "发送手机号",
            "将把当前账号的手机号码作为联系人卡片发送到本会话。",
            Icon::Phone,
            false,
        ),
        Kind::Pack { .. } | Kind::Poll { .. } => return None,
    };
    // CoreState::prompt invalidates the previous overlay, even for two
    // different invite links with the same chat title.
    let generation = s.overlay_generation;
    let target = c.chat;
    let valid = move |s: &CoreState| {
        let Some(c) = &s.choice else { return false };
        if s.overlay_generation != generation || c.chat != target || target != s.store.active_chat {
            return false;
        }
        let chat = target.and_then(|id| s.store.chat(id));
        match c.kind {
            Kind::Block(user, on) => chat.is_some_and(|chat| {
                matches!(chat.peer, Some(ChatPeer::Private(id)) if user == id) && chat.blocked != on
            }),
            Kind::Logout => s.auth.state == "authorizationStateReady",
            Kind::SharePhoneNumber => target.is_some() && target == s.store.active_chat,
            Kind::Invite(ref link) => !link.is_empty(),
            Kind::Join | Kind::Leave => chat.is_some_and(|chat| {
                matches!(
                    chat.peer,
                    Some(ChatPeer::BasicGroup(_) | ChatPeer::Supergroup(_))
                ) && chat.is_member != Some(matches!(c.kind, Kind::Join))
            }),
            _ => false,
        }
    };
    let enabled = valid(s);
    let confirm = move || {
        if b.read(D::default(), valid) {
            b.action(Action::Choose(0));
        }
    };
    let content = row()
        .p_3()
        .rounded_xl()
        .bg(FIELD)
        .child(icon_sized(glyph, 22., if danger { DANGER } else { ACCENT }))
        .child(
            view()
                .gap_2()
                .flex_1()
                .min_w(px(0.))
                .child(heading(&c.title))
                .child(note(if enabled {
                    detail
                } else {
                    "此操作已不可用，请取消后重试。"
                })),
        );
    let ok = if danger {
        btn_danger(label, confirm)
    } else {
        btn_primary(label, confirm)
    };
    Some(sheet_body(
        content,
        row().child(cancel_choice(b, 1)).child(
            ok.test_id("choice-0")
                .disabled(!enabled)
                .disabled_style(|s| s.opacity(0.45)),
        ),
    ))
}

fn mute(b: Bridge, s: &CoreState, c: &Choice) -> View {
    let target = c.chat;
    let generation = s.overlay_generation;
    // Durations are private to the core. Keep their original indices and
    // render the trailing cancel separately from the notification actions.
    let mut labels = c.labels(s, 0);
    labels.pop();
    let mut content = view().gap_2();
    if let Some(chat) = target.and_then(|id| s.store.chat(id)) {
        content = content
            .child(heading(&chat.title))
            .child(note(if chat.muted {
                "当前已静音"
            } else {
                "选择静音时长"
            }));
    }
    let cancel = cancel_choice(b, labels.len());
    for (i, label) in labels.into_iter().enumerate() {
        let icon = match i {
            3 => Icon::Mute,
            4 => Icon::Bell,
            _ => Icon::Clock,
        };
        content = content.child(
            menu_item(icon, label, "", false, move || {
                if b.read(D::default(), |s| {
                    generation == s.overlay_generation
                        && target.is_some()
                        && target == s.store.active_chat
                        && s.choice
                            .as_ref()
                            .is_some_and(|c| c.chat == target && matches!(c.kind, Kind::Mute))
                }) {
                    b.action(Action::Choose(i));
                }
            })
            .test_id(&format!("choice-{i}"))
            .disabled(target.is_none() || target != s.store.active_chat)
            .disabled_style(|s| s.opacity(0.45))
            .bg(FIELD)
            .min_h(px(44.)),
        );
    }
    sheet_body(content, row().child(cancel))
}
