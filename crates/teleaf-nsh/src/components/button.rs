use super::icon::{Icon, icon, icon_sized};
use crate::theme::*;
use nsh_core::prelude::*;

pub fn icon_btn(kind: Icon, tip: &'static str, f: impl Fn() + 'static) -> View {
    icon_btn_state(kind, tip, || false, f)
}

pub fn icon_btn_state(
    kind: Icon,
    tip: &'static str,
    active: impl Fn() -> bool + Copy + 'static,
    f: impl Fn() + 'static,
) -> View {
    let desktop = use_context::<crate::DesktopWindow>().is_some();
    let side = move || {
        px(if !desktop && window().width.0 < COMPACT {
            44.
        } else {
            32.
        })
    };
    view()
        .w(side)
        .h(side)
        .flex_none()
        .rounded_full()
        .items_center()
        .justify_center()
        .bg(move || {
            if active() {
                SURFACE_ACTIVE
            } else {
                nsh_core::color::rgba(0x00000000).into()
            }
        })
        .hover(|s| s.bg(SURFACE_HOVER))
        .tooltip(
            note(tip)
                .bg(PANEL)
                .border_1()
                .border_color(DIVIDER)
                .shadow_sm()
                .rounded_md()
                .px_2()
                .py_1(),
        )
        .on_press(f)
        .child(dynamic(move || {
            icon(kind, if active() { ACCENT } else { MUTED })
        }))
}

fn label_btn(
    label: impl Into<String>,
    f: impl Fn() + 'static,
    fg: AdaptiveColor,
    bg: AdaptiveColor,
) -> View {
    let desktop = use_context::<crate::DesktopWindow>().is_some();
    let touch = move || {
        px(if !desktop && window().width.0 < COMPACT {
            44.
        } else {
            30.
        })
    };
    view()
        .min_h(touch)
        .justify_center()
        .items_center()
        .px_3()
        .py_1()
        .rounded_lg()
        .bg(bg)
        .hover(|s| s.opacity(0.86))
        .active(|s| s.opacity(0.68))
        .on_press(f)
        .child(
            text(label.into())
                .text_color(fg)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM),
        )
}

pub fn btn_ghost(label: impl Into<String>, f: impl Fn() + 'static) -> View {
    label_btn(label, f, ACCENT, FIELD)
}

pub fn btn_primary(label: impl Into<String>, f: impl Fn() + 'static) -> View {
    label_btn(label, f, ON_BRAND, BRAND)
}

pub fn btn_danger(label: impl Into<String>, f: impl Fn() + 'static) -> View {
    label_btn(label, f, DANGER, FIELD)
}

pub fn menu_item(
    glyph: Icon,
    label: impl Into<String>,
    shortcut: impl Into<String>,
    danger: bool,
    f: impl Fn() + 'static,
) -> View {
    let fg = if danger { DANGER } else { INK };
    let icon_fg = if danger { DANGER } else { ACCENT };
    let desktop = use_context::<crate::DesktopWindow>().is_some();
    let min_h = move || {
        px(if !desktop && window().width.0 < COMPACT {
            44.
        } else {
            34.
        })
    };
    let mut item = row()
        .min_h(min_h)
        .px_3()
        .py_1()
        .gap_3()
        .rounded_lg()
        .hover(|s| s.bg(SURFACE_HOVER))
        .active(|s| s.opacity(0.75))
        .on_press(f)
        .child(icon_sized(glyph, 17., icon_fg))
        .child(
            text(label.into())
                .flex_1()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .truncate(),
        );
    let shortcut = shortcut.into();
    if !shortcut.is_empty() && !cfg!(any(target_os = "ios", target_os = "android")) {
        item = item.child(
            text(shortcut)
                .text_size(px(11.5))
                .text_color(MUTED)
                .flex_none(),
        );
    }
    item
}

pub fn toggle_switch(label: impl Into<String>, on: bool, f: impl Fn() + 'static) -> View {
    use nsh_core::{AccessibilityState, Checked};
    row()
        .px_3()
        .py_2()
        .rounded_xl()
        .bg(FIELD)
        .hover(|s| s.bg(SURFACE_HOVER))
        .justify_between()
        .role(AccessibilityRole::Switch)
        .accessibility_state(move || AccessibilityState {
            checked: Some(if on { Checked::True } else { Checked::False }),
            ..AccessibilityState::default()
        })
        .on_press(f)
        .child(
            text(label.into())
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(INK),
        )
        .child(
            view()
                .w(px(40.))
                .h(px(22.))
                .p(px(2.))
                .rounded_full()
                .flex_row()
                .items_center()
                .bg(if on { BRAND } else { BADGE_MUTED })
                .child(
                    view()
                        .w(px(18.))
                        .h(px(18.))
                        .rounded_full()
                        .bg(AVATAR_INK)
                        .shadow_xs()
                        .ml(px(if on { 18. } else { 0. })),
                ),
        )
}

pub fn underline_tab(label: impl Into<String>, on: bool, f: impl Fn() + 'static) -> View {
    folder_tab(label, 0, on, f)
}

pub fn folder_tab(
    label: impl Into<String>,
    badge: usize,
    on: bool,
    f: impl Fn() + 'static,
) -> View {
    let mut inner = row().gap_1().child(
        text(label.into())
            .text_size(px(13.))
            .text_color(if on { ACCENT } else { MUTED })
            .font_weight(if on {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            }),
    );
    if badge > 0 {
        let count = if badge > 99 {
            "99+".into()
        } else {
            badge.to_string()
        };
        inner = inner.child(
            view()
                .min_w(px(18.))
                .h(px(17.))
                .px(px(5.))
                .rounded_full()
                .items_center()
                .justify_center()
                .bg(if on { BRAND } else { SURFACE_ELEVATED })
                .child(
                    text(count)
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if on { ON_BRAND } else { MUTED }),
                ),
        );
    }
    view()
        .h(px(38.))
        .justify_center()
        .px_2()
        .hover(|s| s.opacity(0.85))
        .on_press(f)
        .border_b(px(2.5))
        .border_b_color(if on {
            BRAND
        } else {
            nsh_core::color::rgba(0x00000000).into()
        })
        .child(inner)
}
