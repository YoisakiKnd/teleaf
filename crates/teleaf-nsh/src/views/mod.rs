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
mod social;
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

use teleaf_core::animation::SYSTEM_VIDEO;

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

fn toggle_state(on: bool) -> nsh_core::AccessibilityState {
    use nsh_core::Checked;
    nsh_core::AccessibilityState {
        pressed: Some(if on { Checked::True } else { Checked::False }),
        ..Default::default()
    }
}

fn chip(label: &str, on: bool, f: impl Fn() + 'static) -> View {
    button(label, f)
        .role(AccessibilityRole::Button)
        .label(label.to_owned())
        .accessibility_state(toggle_state(on))
        .flex_row()
        .gap_1()
        .bg(if on { ACTIVE } else { FIELD })
        .child(on.then(|| icon_sized(Icon::Check, 14., ACCENT)))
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

pub(crate) fn startup_error(error: String, retry: impl Fn() + 'static) -> AnyElement {
    keyboard_avoiding_view()
        .bg(BG)
        .text_color(INK)
        .text_size(px(14.5))
        .test_id("startup-error")
        .child(header_bar(
            view()
                .child(chrome::mark(24.))
                .child(heading("Teleaf").text_color(ACCENT).flex_1().truncate())
                .child(
                    use_context::<DesktopWindow>()
                        .and_then(|d| d.pin)
                        .map(window_pin),
                ),
        ))
        .child(
            scroll().flex_1().child(
                view()
                    .my_6()
                    .mx_4()
                    .p_6()
                    .gap_3()
                    .w_full()
                    .max_w(px(440.))
                    .self_center()
                    .bg(PANEL)
                    .border_1()
                    .border_color(DIVIDER)
                    .shadow_sm()
                    .rounded_2xl()
                    .child(
                        row()
                            .gap_3()
                            .child(chrome::mark(40.))
                            .child(heading("无法启动 Teleaf").text_size(px(19.)).flex_1()),
                    )
                    .child(
                        text(error)
                            .text_size(px(13.5))
                            .text_color(DANGER)
                            .selectable(true),
                    )
                    .child(note("如果已有另一个 Teleaf 实例正在运行，请先关闭后重试。"))
                    .child(
                        row()
                            .justify_end()
                            .mt_2()
                            .child(btn_primary("重试", retry).test_id("startup-retry")),
                    ),
            ),
        )
        .into_element()
}
