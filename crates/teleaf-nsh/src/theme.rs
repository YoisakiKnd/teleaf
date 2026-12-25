use nsh_core::element::input;
use nsh_core::prelude::*;

pub const COMPACT: f32 = 720.;

pub fn available_width() -> f32 {
    let edges = safe_area();
    (window().width - edges.left - edges.right).0.max(0.)
}

pub fn touch_compact(desktop: bool) -> bool {
    !desktop && available_width() < COMPACT
}

// Core #a6d189 sage-green brand tokens (WCAG AA+ contrast tuned for Day & Night).
pub const BRAND: AdaptiveColor = AdaptiveColor::rgb(0xa6d189, 0xa6d189);
pub const ON_BRAND: AdaptiveColor = AdaptiveColor::rgb(0x142211, 0x142211);
pub const ACCENT_INK: AdaptiveColor = AdaptiveColor::rgb(0x346822, 0xa6d189);

// Chrome & surfaces
pub const SURFACE_PRIMARY: AdaptiveColor = AdaptiveColor::rgb(0xffffff, 0x171e24);
pub const SURFACE_ELEVATED: AdaptiveColor = AdaptiveColor::rgb(0xf1f4f1, 0x222c34);
pub const SURFACE_HOVER: AdaptiveColor = AdaptiveColor::rgb(0xe8ede7, 0x28343d);
pub const SURFACE_ACTIVE: AdaptiveColor = AdaptiveColor::rgb(0xe2f1d7, 0x253923);
pub const DIVIDER: AdaptiveColor = AdaptiveColor::rgb(0xe1e7e0, 0x0f1419);

// Chat wallpaper canvas & clearly-separated message bubbles
pub const CANVAS_CHAT: AdaptiveColor = AdaptiveColor::rgb(0xdce9d8, 0x101920);
pub const WALLPAPER_INK: AdaptiveColor = AdaptiveColor::rgb(0xc6d9c1, 0x1c2930);
pub const CHAT_ACTIVE: AdaptiveColor = AdaptiveColor::rgb(0xc6e6b3, 0x34513b);
pub const CHAT_ACTIVE_META: AdaptiveColor = AdaptiveColor::rgb(0x385631, 0xd1e9d0);
pub const BUBBLE_IN: AdaptiveColor = AdaptiveColor::rgb(0xffffff, 0x1c252d);
pub const BUBBLE_IN_BORDER: AdaptiveColor = AdaptiveColor::rgb(0xd6e3d3, 0x23303b);
pub const BUBBLE_OUT: AdaptiveColor = AdaptiveColor::rgb(0xe8f9dc, 0x283f24);
pub const BUBBLE_OUT_BORDER: AdaptiveColor = AdaptiveColor::rgb(0xc7e3b7, 0x304e2d);
pub const BUBBLE_OUT_META: AdaptiveColor = AdaptiveColor::rgb(0x3d7029, 0xa6d189);
pub const PILL_BG: AdaptiveColor = AdaptiveColor::rgb(0xc0cec0, 0x1b252e);
pub const PILL_INK: AdaptiveColor = AdaptiveColor::rgb(0x2b3a2b, 0xbcc9c1);
pub const CODE_BG: AdaptiveColor = AdaptiveColor::rgb(0xe7efe5, 0x12181f);
pub const SELECTED_RING: AdaptiveColor = AdaptiveColor::rgb(0x56963e, 0xa6d189);
pub const SELECTED_BUBBLE_IN: AdaptiveColor = AdaptiveColor::rgb(0xf4fbf0, 0x223029);
pub const SELECTED_BUBBLE_OUT: AdaptiveColor = AdaptiveColor::rgb(0xdcf4c9, 0x304c2b);
pub const SEARCH_HIT_BG: AdaptiveColor = AdaptiveColor::rgb(0xffe082, 0x6b5314);
pub const SEARCH_HIT_INK: AdaptiveColor = AdaptiveColor::rgb(0x1f1804, 0xfff3cd);

// Text & status indicators
pub const BADGE_MUTED: AdaptiveColor = AdaptiveColor::rgb(0xc3cbc2, 0x38454f);
pub const INK: AdaptiveColor = AdaptiveColor::rgb(0x161d17, 0xedf3ee);
pub const MUTED: AdaptiveColor = AdaptiveColor::rgb(0x606d63, 0x9dada7);
pub const DANGER: AdaptiveColor = AdaptiveColor::rgb(0xd9383a, 0xf28b82);
pub const ONLINE: AdaptiveColor = AdaptiveColor::rgb(0x3da62d, 0xa6d189);

// Rich Telegram 7-peer avatar palette (paired with crisp white initials) & group author colors.
pub const AVATAR_INK: AdaptiveColor = AdaptiveColor::rgb(0xffffff, 0xffffff);
pub const PEER_COLORS: [AdaptiveColor; 7] = [
    AdaptiveColor::rgb(0xe06c75, 0xd4636c),
    AdaptiveColor::rgb(0xe8944a, 0xdc8b43),
    AdaptiveColor::rgb(0x8e77d8, 0x856ece),
    AdaptiveColor::rgb(0x62ad4b, 0x5ca346),
    AdaptiveColor::rgb(0x49aeb0, 0x43a2a4),
    AdaptiveColor::rgb(0x4f93ce, 0x4989c2),
    AdaptiveColor::rgb(0xd96b98, 0xcc638e),
];
pub const PEER_INK: [AdaptiveColor; 7] = [
    AdaptiveColor::rgb(0xc4434d, 0xf28b94),
    AdaptiveColor::rgb(0xc2671b, 0xf5ad6e),
    AdaptiveColor::rgb(0x6b50bd, 0xbba8f9),
    ACCENT_INK,
    AdaptiveColor::rgb(0x1e8385, 0x7ad6d8),
    AdaptiveColor::rgb(0x276fab, 0x82bcf2),
    AdaptiveColor::rgb(0xb84072, 0xf297bd),
];

pub use crate::components::button::btn_ghost as button;
pub use {
    ACCENT_INK as ACCENT, CANVAS_CHAT as BG, SURFACE_ACTIVE as ACTIVE, SURFACE_ELEVATED as FIELD,
    SURFACE_PRIMARY as PANEL,
};

pub fn row() -> View {
    view().flex_row().items_center().gap_2()
}
pub fn note(value: impl Into<String>) -> Text {
    text(value.into()).text_size(px(12.)).text_color(MUTED)
}
pub fn heading(value: impl Into<String>) -> Text {
    text(value.into())
        .text_size(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(INK)
}

#[derive(Clone, Copy)]
pub struct MessageScale(pub Signal<u8>);

impl MessageScale {
    pub fn size(self) -> Points {
        px(14.5 * f32::from(self.0.get()) / 100.)
    }
}

#[derive(Clone, Copy)]
pub struct Ime(pub Signal<bool>);

fn bind_ime(mut editor: Input) -> Input {
    if let Some(Ime(marked)) = use_context::<Ime>() {
        editor = editor
            .on_composition_change(move |c: &Composition| marked.set(c.composing))
            .on_blur(move || marked.set(false));
    }
    editor
}

pub fn field(label: &str) -> Input {
    bind_ime(input())
        .placeholder(label.to_owned())
        .px_3()
        .py_2()
        .bg(FIELD)
        .text_color(INK)
        .rounded_xl()
        .text_size(px(14.5))
}

pub fn bare_field(label: &str) -> Input {
    bind_ime(input())
        .placeholder(label.to_owned())
        .px_3()
        .py_2()
        .bg(nsh_core::color::rgba(0x00000000))
        .text_color(INK)
        .text_size(px(14.5))
}
