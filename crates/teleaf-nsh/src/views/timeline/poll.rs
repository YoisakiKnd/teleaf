use super::*;
use nsh_core::{AccessibilityState, Checked};
use teleaf_core::store::PollInfo;

fn indicator(multi: bool, checked: bool) -> View {
    let mark = view()
        .w(px(18.))
        .h(px(18.))
        .flex_none()
        .border_1()
        .border_color(if checked { ACCENT } else { MUTED })
        .items_center()
        .justify_center();
    if multi {
        mark.rounded_sm()
            .bg(if checked { BRAND } else { PANEL })
            .child(checked.then(|| icon_sized(Icon::Check, 14., ON_BRAND)))
    } else {
        mark.rounded_full()
            .child(checked.then(|| view().w(px(10.)).h(px(10.)).rounded_full().bg(ACCENT)))
    }
}

pub(super) fn poll(b: Bridge, id: i64, p: &PollInfo, selecting: bool) -> View {
    let answers = signal(
        p.options
            .iter()
            .enumerate()
            .filter_map(|(i, o)| o.chosen.then_some(i))
            .collect::<Vec<_>>(),
    );
    let multi = p.allows_multiple_answers;
    let voted = p.voted();
    let results = p.is_closed || voted;
    let allowed = !selecting && !p.is_closed && !(p.is_quiz && voted);
    // A recycled row or a poll update must not turn a queued choice into a
    // vote for another option, or a retraction of a newer answer.
    let chat = b.read(D::default(), |s| s.store.active_chat);
    let original = stored(p.clone());
    let picker = use_context::<app::DockedPicker>();
    let current = move || {
        original.try_with(|expected| {
            // Stickers and GIFs share an overlay in core, but only an inline
            // picker leaves the conversation uncovered. Check the live layout.
            let docked = picker.is_some_and(|p| p.0.get_untracked());
            b.read(D::default(), |s| {
                chat.is_some()
                    && s.store.active_chat == chat
                    && s.active_overlay()
                        .is_none_or(|layer| layer == Layer::Stickers && docked)
                    && s.multi_select.is_empty()
                    && s.store
                        .messages
                        .iter()
                        .find(|m| m.id == id)
                        .and_then(Message::poll)
                        .is_some_and(|poll| poll == expected)
            })
        }) == Some(true)
    };
    let correct = p
        .correct_option_id
        .filter(|&i| p.is_quiz && results && i < p.options.len());
    let mut panel = view()
        .gap_1()
        .test_id(&format!("poll-{id}"))
        .child(heading(&p.question).text_size(px(15.)))
        .child(note(p.label()));
    for (i, o) in p.options.iter().enumerate() {
        let chosen = o.chosen;
        let checked = move || answers.with(|v| v.contains(&i));
        let mut content = view()
            .min_w(px(0.))
            .flex_grow(1.)
            .flex_shrink(1.)
            .gap_1()
            .child(text(o.text.clone()).text_color(INK));
        if results {
            let mut stats = row()
                .gap_1()
                .flex_wrap()
                .child(note(format!("{} 票 · {}%", o.voter_count, o.percentage)));
            if let Some(answer) = correct {
                if i == answer {
                    stats = stats
                        .child(icon_sized(Icon::Check, 14., ACCENT))
                        .child(note("正确答案").text_color(ACCENT));
                } else if chosen {
                    stats = stats
                        .child(icon_sized(Icon::Close, 14., DANGER))
                        .child(note("回答错误").text_color(DANGER));
                }
            }
            content = content.child(stats).child(
                view().h(px(4.)).bg(FIELD).rounded_full().child(
                    view()
                        .bg(BRAND)
                        .rounded_full()
                        .h_full()
                        .w(percentage(f32::from(o.percentage) / 100.)),
                ),
            );
        }
        let mut item = row()
            .min_h(px(44.))
            .px_2()
            .py_1()
            .rounded_lg()
            .test_id(&format!("vote-{id}-{i}"))
            .role(if multi {
                AccessibilityRole::Checkbox
            } else {
                AccessibilityRole::Radio
            })
            .accessibility_state(move || AccessibilityState {
                checked: Some(if checked() {
                    Checked::True
                } else {
                    Checked::False
                }),
                ..Default::default()
            })
            .disabled(!allowed)
            .child(dynamic(move || indicator(multi, checked())))
            .child(content);
        if allowed {
            item = item
                .hover(|s| s.bg(SURFACE_HOVER))
                .active(|s| s.bg(ACTIVE))
                .on_long_press(move || {
                    if current() {
                        select(b, id, Action::Menu);
                    }
                })
                .on_press(move || {
                    if !current() {
                        return;
                    }
                    if multi {
                        answers.update(|v| {
                            if let Some(pos) = v.iter().position(|x| *x == i) {
                                v.remove(pos);
                            } else {
                                v.push(i);
                            }
                        });
                    } else {
                        b.dispatch(Cmd::VotePoll {
                            message_id: id,
                            options: if chosen { vec![] } else { vec![i] },
                        });
                    }
                });
        } else {
            // Read-only answers belong to the surrounding message's gestures.
            item = item.pointer_events(PointerEvents::None);
        }
        panel = panel.child(item);
    }
    if allowed && multi {
        panel = panel.child(
            btn_primary(
                if voted {
                    "更新选择"
                } else {
                    "提交选择"
                },
                move || {
                    if !current() {
                        return;
                    }
                    let mut options = answers.get_untracked();
                    options.sort_unstable();
                    if !options.is_empty() || voted {
                        b.dispatch(Cmd::VotePoll {
                            message_id: id,
                            options,
                        });
                    }
                },
            )
            .disabled(move || !voted && answers.with(Vec::is_empty))
            .disabled_style(|s| s.opacity(0.55)),
        );
    }
    if p.is_quiz && results && !p.explanation.is_empty() {
        panel = panel.child(text(p.explanation.clone()));
    }
    panel.child(
        button("投票详情", move || {
            if current() {
                select(b, id, Action::Poll);
            }
        })
        .disabled(selecting),
    )
}
