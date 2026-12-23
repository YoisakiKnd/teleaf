//! Adapted from Telegram Desktop's computeColumnLayout: allocate the list
//! by ratio, keeping the chat usable even with a third pane open.
use super::*;
use teleaf_core::config::Preferences;

const MIN_LIST: f32 = 260.;
const MIN_CHAT: f32 = 380.;
const MIN_RIGHT: f32 = 292.;
pub(super) const TWO_COLUMNS: f32 = MIN_LIST + MIN_CHAT;
pub(super) const THREE_COLUMNS: f32 = TWO_COLUMNS + MIN_RIGHT;
// Telegram Desktop's standard 5/14 split, expressed in thousandths.
pub(super) const DEFAULT_SHARE: u16 = 357;

pub(super) fn available() -> f32 {
    let edges = safe_area();
    (window().width - edges.left - edges.right).0.max(0.)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Columns {
    pub left: f32,
    pub right: f32,
}

impl Columns {
    pub fn fit(body: f32, share: u16, list: bool, requested: f32) -> Self {
        let third = requested > 0. && body >= THREE_COLUMNS;
        let budget = body - MIN_CHAT;
        let left = if !list {
            0.
        } else if body < TWO_COLUMNS {
            body
        } else {
            let max = if third { budget - MIN_RIGHT } else { budget };
            (body * f32::from(share) / 1000.)
                .round()
                .clamp(MIN_LIST, max)
        };
        let right = if third {
            requested.min(budget - left)
        } else {
            0.
        };
        Self { left, right }
    }
}

// NSH captures the pointer for the full drag. Offsets are relative to the
// press, not the previous frame. Only commit the preference on release.
pub(super) fn divider(b: Bridge, columns: Memo<Columns>, share: Signal<u16>) -> impl IntoElement {
    let start = stored((0., 0_u16));
    let resize = move |offset: &Points| {
        let body = available();
        let max = body
            - MIN_CHAT
            - if columns.get_untracked().right > 0. {
                MIN_RIGHT
            } else {
                0.
            };
        let (left, original) = start.get();
        if max > MIN_LIST {
            let target = (left + offset.0).clamp(MIN_LIST, max);
            share.set(if target == left {
                original
            } else {
                (target * 1000. / body).round() as u16
            });
        }
    };
    view()
        .absolute()
        .top_0()
        .bottom_0()
        .left(move || px(columns.get().left))
        .w(px(0.))
        .child(
            nsh_base::resize_handle()
                .accessibility_label("调整会话列表宽度")
                .on_drag_start(move || {
                    start.replace((columns.get_untracked().left, share.get_untracked()));
                })
                .on_drag_move(resize)
                .on_drag_end(move |offset: &Points| {
                    resize(offset);
                    let value = share.get_untracked();
                    if value != start.get().1 {
                        settings::save(
                            b,
                            Preferences {
                                sidebar_share: Some(value),
                                ..Default::default()
                            },
                        );
                    }
                })
                .child(
                    view()
                        .test_id("sidebar-divider")
                        .w_full()
                        .h_full()
                        .group_hover(|s| s.bg(BRAND).opacity(0.25))
                        .group_active(|s| s.bg(BRAND).opacity(0.55)),
                ),
        )
}
