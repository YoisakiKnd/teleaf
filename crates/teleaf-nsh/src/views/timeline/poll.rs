use super::*;
use teleaf_core::store::PollInfo;

pub(super) fn poll(b: Bridge, id: i64, p: &PollInfo) -> View {
    let answers = signal(
        p.options
            .iter()
            .enumerate()
            .filter_map(|(i, o)| o.chosen.then_some(i))
            .collect::<Vec<_>>(),
    );
    let multi = p.allows_multiple_answers;
    let allowed = !p.is_closed && !(p.is_quiz && p.voted());
    let mut panel = view()
        .gap_1()
        .test_id(&format!("poll-{id}"))
        .child(heading(&p.question).text_size(px(15.)))
        .child(note(p.label()));
    for (i, o) in p.options.iter().enumerate() {
        let label = o.text.clone();
        let pct = o.percentage;
        let chosen = o.chosen;
        let mut item = view()
            .py_2()
            .gap_1()
            .test_id(&format!("vote-{id}-{i}"))
            .child(
                row()
                    .child(
                        text(move || {
                            format!(
                                "{} {label}",
                                if answers.with(|v| v.contains(&i)) {
                                    "●"
                                } else {
                                    "○"
                                }
                            )
                        })
                        .flex_1(),
                    )
                    .child(note(format!("{pct}%"))),
            )
            .child(
                view().h(px(4.)).bg(FIELD).rounded_full().child(
                    view()
                        .bg(BRAND)
                        .h_full()
                        .w(percentage(f32::from(pct) / 100.)),
                ),
            );
        if allowed {
            item = item.on_press(move || {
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
        }
        panel = panel.child(item);
    }
    if allowed && multi {
        let voted = p.voted();
        panel = panel.child(btn_primary(
            if voted {
                "更新选择"
            } else {
                "提交选择"
            },
            move || {
                let mut options = answers.get_untracked();
                options.sort_unstable();
                if !options.is_empty() || voted {
                    b.dispatch(Cmd::VotePoll {
                        message_id: id,
                        options,
                    });
                }
            },
        ));
    }
    if p.is_quiz && (p.voted() || p.is_closed) {
        if let Some(i) = p.correct_option_id {
            panel = panel.child(note(format!("正确选项：{}", i + 1)).text_color(ACCENT));
        }
        if !p.explanation.is_empty() {
            panel = panel.child(text(p.explanation.clone()));
        }
    }
    panel.child(button("投票详情", move || select(b, id, Action::Poll)))
}
