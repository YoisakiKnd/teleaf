pub mod app;
mod attachments;
mod auth;
mod chat_info;
mod chat_list;
mod chrome;
mod columns;
mod composer;
mod media_viewer;
mod message_menu;
mod modals;
mod overlays;
mod picker;
mod proxy;
mod quick_switcher;
mod search;
mod settings;
mod stickers;
pub(crate) mod timeline;
mod topics;

use crate::components::{
    avatar,
    button::{
        btn_danger, btn_primary, folder_tab, icon_btn, icon_btn_state, menu_item, toggle_switch,
        underline_tab,
    },
    icon::{Icon, icon, icon_sized},
    wallpaper::wallpaper,
};
use crate::{DesktopWindow, bridge::CoreBridge as Bridge, theme::*};
use nsh_core::prelude::*;
use teleaf_core::{Action, Command as Cmd, CoreDelta as D, CoreOverlay as Layer};

// The Rust API of NSH 0.10.1 exposes reactive insets, not a separate
// KeyboardAvoidingView. Keep the native safe edges and reserve only the
// keyboard overlap above the home indicator, including on modal surfaces.
pub(crate) fn keyboard_avoiding_view() -> View {
    view()
        .flex_1()
        .p_safe_area()
        .mb(|| (keyboard_height() - safe_area().bottom).max(px(0.)))
}

fn window_pin(pin: Signal<bool>) -> AnyElement {
    dynamic(move || {
        let tip = if pin.get() {
            "取消窗口置顶"
        } else {
            "窗口置顶"
        };
        icon_btn_state(
            Icon::Pushpin,
            tip,
            move || pin.get(),
            move || pin.update(|v| *v = !*v),
        )
        .test_id("window-pin")
    })
    .into_element()
}

fn action(b: Bridge, label: &str, intent: Action) -> View {
    button(label, move || b.action(intent))
}

fn chip(label: &str, on: bool, f: impl Fn() + 'static) -> View {
    button(
        if on {
            format!("✓ {label}")
        } else {
            label.into()
        },
        f,
    )
    .bg(if on { ACTIVE } else { FIELD })
}

fn cancel(b: Bridge) -> View {
    action(b, "取消", Action::Cancel)
}

/// Integrated window title bar. NEVER set `.px_*()` / `.pl()` / `.pr()` on
/// `nsh_base::title_bar()` itself, because `TitleBar` manages dynamic `pl`/`pr`
/// to step clear of macOS traffic lights and Windows/GTK caption buttons!
/// Put horizontal padding on the inner row instead.
pub(crate) fn window_bar(height: f32, inner: View) -> nsh_base::TitleBarElement {
    nsh_base::title_bar()
        .h(px(height))
        .w_full()
        .flex_none()
        .child(
            inner
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .flex_row()
                .items_center()
                .px_3()
                .gap_2(),
        )
}

pub(crate) fn header_bar(inner: View) -> nsh_base::TitleBarElement {
    window_bar(chrome::TOOLBAR_HEIGHT, inner)
        .bg(PANEL)
        .border_b_1()
        .border_b_color(DIVIDER)
}
