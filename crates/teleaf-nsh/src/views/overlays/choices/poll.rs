use super::*;
use nsh_core::{AccessibilityState, Checked};
use teleaf_core::{menu, store::PollInfo};

// Action::Choose takes an index in operations::Choice::rows. Besides the
// options, those indices depend on votes, permission updates and closure.
// Check the entire mapping again at press time, never a translated label.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Rows {
    generation: u64,
    chat: i64,
    message: i64,
    poll: i64,
    checked: u32,
    chosen: u32,
    read_only: bool,
    submit: Option<usize>,
    retract: Option<usize>,
    stop: Option<usize>,
    cancel: usize,
}

impl Rows {
    fn resolve(s: &CoreState) -> Option<(Self, &PollInfo)> {
        let c = s.choice.as_ref()?;
        let Kind::Poll {
            message,
            poll,
            checked,
        } = c.kind
        else {
            return None;
        };
        let chat = c.chat.filter(|id| Some(*id) == s.store.active_chat)?;
        let p = s
            .selected_message()
            .filter(|m| m.id == message)?
            .poll()
            .filter(|p| p.poll_id == poll)?;
        let chosen = p
            .options
            .iter()
            .enumerate()
            .fold(0, |mask, (i, o)| mask | (u32::from(o.chosen) << i));
        let mut index = p.options.len()..;
        let mut next = |allowed| {
            if !p.is_closed && allowed {
                index.next()
            } else {
                None
            }
        };
        let rows = Self {
            generation: s.overlay_generation,
            chat,
            message,
            poll,
            checked,
            chosen,
            read_only: p.is_closed || (p.is_quiz && p.voted()),
            submit: next(p.allows_multiple_answers),
            retract: next(p.voted() && !p.is_quiz),
            stop: next(menu::permissions(s).is_some_and(|perm| perm.edit)),
            cancel: index.start,
        };
        Some((rows, p))
    }

    fn choose(self, b: Bridge, index: usize) {
        if b.read(D::default(), |s| {
            Self::resolve(s).is_some_and(|(rows, _)| rows == self)
        }) {
            b.action(Action::Choose(index));
        }
    }
}

pub(super) fn panel(b: Bridge) -> View {
    // Keep the scroll view mounted when choosing an option near the end of
    // a long poll. Only its children and the fixed footer need refreshing.
    let updates = D::OVERLAY | D::TIMELINE | D::ACTIVE_CHAT;
    // Own the confirmation under the live stop action, not the options.
    // Unrelated updates keep that owner. Losing the target or permission
    // disposes it, so a later restoration cannot revive a pending stop.
    let stop = computed(move || {
        b.read(updates, |s| {
            let (rows, _) = Rows::resolve(s)?;
            Some((rows, rows.stop?))
        })
    });
    sheet_body(
        view()
            .gap_2()
            .child(dynamic(move || b.read(updates, |s| options(b, s))))
            .child(dynamic(move || {
                let (rows, i) = stop.get()?;
                Some(stop_control(b, rows, i))
            })),
        row().child(dynamic(move || b.read(updates, |s| footer(b, s)))),
    )
}

fn options(b: Bridge, s: &CoreState) -> View {
    let Some((rows, p)) = Rows::resolve(s) else {
        return view().child(note("这条投票已不可用"));
    };
    let results = p.voted() || p.is_closed;
    let mut content = view()
        .gap_2()
        .child(heading(&p.question))
        .child(note(p.label()));
    for (i, option) in p.options.iter().enumerate() {
        let multi = p.allows_multiple_answers;
        let selected = if multi && !rows.read_only {
            rows.checked & (1 << i) != 0
        } else {
            option.chosen
        };
        let mut indicator = view()
            .w(px(19.))
            .h(px(19.))
            .flex_none()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(if selected { ACCENT } else { MUTED });
        indicator = if multi {
            indicator.rounded_md()
        } else {
            indicator.rounded_full()
        };
        if selected {
            indicator = indicator
                .bg(BRAND)
                .child(icon_sized(Icon::Check, 15., ON_BRAND));
        }
        let mut label = view().flex_1().min_w(px(0.)).gap_1().child(
            text(option.text.clone())
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM),
        );
        if results {
            let mut stats = row()
                .flex_wrap()
                .child(note(format!("{}%", option.percentage)))
                .child(note(format!("{} 票", option.voter_count)));
            if option.chosen {
                stats = stats.child(note("已投").text_color(ACCENT));
            }
            if p.is_quiz && p.correct_option_id == Some(i) {
                stats = stats.child(note("正确答案").text_color(ACCENT));
            }
            label = label.child(stats).child(
                view().h(px(4.)).rounded_full().bg(DIVIDER).child(
                    view()
                        .rounded_full()
                        .h_full()
                        .bg(BRAND)
                        .w(percentage(f32::from(option.percentage) / 100.)),
                ),
            );
        }
        content = content.child(
            row()
                .min_h(px(44.))
                .px_3()
                .py_2()
                .gap_3()
                .rounded_xl()
                .bg(if selected { ACTIVE } else { FIELD })
                .hover(|s| s.bg(SURFACE_HOVER))
                .test_id(&format!("choice-{i}"))
                .role(if multi {
                    AccessibilityRole::Checkbox
                } else {
                    AccessibilityRole::Radio
                })
                .accessibility_state(move || AccessibilityState {
                    checked: Some(if selected {
                        Checked::True
                    } else {
                        Checked::False
                    }),
                    selected,
                    ..Default::default()
                })
                .disabled(rows.read_only)
                .on_press(move || rows.choose(b, i))
                .child(indicator)
                .child(label),
        );
    }
    if p.is_quiz && results && !p.explanation.is_empty() {
        content = content.child(
            view()
                .gap_1()
                .p_3()
                .bg(FIELD)
                .rounded_xl()
                .child(note("解析"))
                .child(text(p.explanation.clone())),
        );
    }
    if let Some(i) = rows.retract {
        content = content
            .child(button("撤回投票", move || rows.choose(b, i)).test_id(&format!("choice-{i}")));
    }
    content
}

fn stop_control(b: Bridge, rows: Rows, i: usize) -> AnyElement {
    let confirming = signal(false);
    dynamic(move || {
        if confirming.get() {
            view()
                .gap_2()
                .child(note("结束后将无法继续投票。").text_color(DANGER))
                .child(
                    row()
                        .justify_end()
                        .child(button("继续投票", move || confirming.set(false)))
                        .child(
                            btn_danger("确认结束", move || rows.choose(b, i))
                                .test_id("poll-confirm-stop"),
                        ),
                )
        } else {
            btn_danger("结束投票", move || confirming.set(true)).test_id(&format!("choice-{i}"))
        }
    })
}

fn footer(b: Bridge, s: &CoreState) -> View {
    let Some((rows, p)) = Rows::resolve(s) else {
        return cancel_choice(b, 0);
    };
    let mut actions = row().flex_wrap().child(cancel_choice(b, rows.cancel));
    if let Some(i) = rows.submit.filter(|_| !rows.read_only) {
        // The core submits only indices still present in the live poll.
        // An empty answer would retract a vote, not save a selection.
        let has_answer = (0..p.options.len()).any(|j| rows.checked & (1 << j) != 0);
        actions = actions.child(
            btn_primary(
                if p.voted() {
                    "更新选择"
                } else {
                    "提交选择"
                },
                move || rows.choose(b, i),
            )
            .test_id(&format!("choice-{i}"))
            .disabled(!has_answer)
            .disabled_style(|s| s.opacity(0.45)),
        );
    }
    actions
}
