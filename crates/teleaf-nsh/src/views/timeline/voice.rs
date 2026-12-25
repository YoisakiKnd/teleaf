//! One streaming player per conversation. Its lifetime is independent of
//! recycled rows; only the current card observes progress events.
use super::*;
use nsh_core::audio::AudioEvent;
use std::{future::poll_fn, time::Duration};

#[derive(Clone, Copy)]
pub(super) struct Voice {
    selected: Signal<Option<Playback>>,
    failed: Signal<Option<(i64, i32)>>,
    paused: Signal<bool>,
    position: Signal<Duration>,
    duration: Signal<Duration>,
    player: Stored<Option<AudioPlayer>>,
}

pub(super) fn install(b: Bridge, chat: i64, blocked: Memo<bool>) -> Voice {
    let voice = Voice {
        selected: signal(None),
        failed: signal(None),
        paused: signal(false),
        position: signal(Duration::ZERO),
        duration: signal(Duration::ZERO),
        player: stored(None),
    };
    provide_context(voice);
    let current = current_playback(b, chat, MediaKind::Voice, voice.selected, blocked);
    effect(move || {
        let Some(source) = current.get() else {
            return;
        };
        voice.paused.set(false);
        voice.position.set(Duration::ZERO);
        voice
            .duration
            .set(Duration::from_secs(source.seconds.into()));
        let player = audio_player(&source.path, Default::default());
        player.play();
        voice.player.replace(Some(player));
        cleanup(move || {
            voice.player.try_with(Option::take);
        });
        // NSH cancels this task with the effect. Borrow the handle for a
        // single poll, never across await, so controls can use it meanwhile.
        spawn(async move {
            let mut started = false;
            while let Some(event) = poll_fn(|cx| {
                voice.player.with(|p| match p {
                    Some(p) => p.poll_next(cx),
                    None => std::task::Poll::Ready(None),
                })
            })
            .await
            {
                match event {
                    AudioEvent::Playing => {
                        voice.paused.set(false);
                        if !started {
                            started = true;
                            b.dispatch(Cmd::VoiceStarted {
                                chat_id: chat,
                                message_id: source.id,
                                file_id: source.file,
                            });
                        }
                    }
                    AudioEvent::Paused => voice.paused.set(true),
                    AudioEvent::Load { duration: Some(d) } => voice.duration.set(d),
                    AudioEvent::Progress { position, duration } => {
                        if let Some(d) = duration {
                            voice.duration.set(d);
                        }
                        voice.position.set(position);
                    }
                    AudioEvent::Ended => {
                        voice.selected.set(None);
                        return;
                    }
                    AudioEvent::Failed { .. } => break,
                    _ => (),
                }
            }
            voice.failed.set(Some((source.id, source.file)));
            voice.selected.set(None);
        });
    });
    voice
}

fn time(d: Duration) -> String {
    format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60)
}

impl Voice {
    pub(super) fn bar(self, b: Bridge, jump: Signal<Option<i64>>) -> AnyElement {
        dynamic(move || {
            let active = self.selected.get()?;
            let id = active.id;
            let sender = b.read(D::TIMELINE, |s| {
                s.store
                    .messages
                    .iter()
                    .find(|m| m.id == id)
                    .map(|m| s.store.sender_label(m))
                    .unwrap_or_else(|| "语音消息".into())
            });
            let width = stored(0.0f32);
            Some(
                row()
                    .px_3()
                    .py_1()
                    .h(px(44.))
                    .flex_none()
                    .bg(PANEL)
                    .border_b_1()
                    .border_b_color(DIVIDER)
                    .gap_2()
                    .test_id("voice-bar")
                    .child(
                        view()
                            .w(px(30.))
                            .h(px(30.))
                            .flex_none()
                            .rounded_full()
                            .bg(BRAND)
                            .items_center()
                            .justify_center()
                            .test_id("voice-bar-toggle")
                            .label(move || {
                                if self.paused.get() {
                                    "继续播放语音"
                                } else {
                                    "暂停语音"
                                }
                            })
                            .on_press(move || {
                                self.player.with(|p| {
                                    if let Some(p) = p {
                                        if self.paused.get_untracked() {
                                            p.play()
                                        } else {
                                            p.pause()
                                        }
                                    }
                                });
                            })
                            .child(dynamic(move || {
                                icon_sized(
                                    if self.paused.get() {
                                        Icon::Play
                                    } else {
                                        Icon::Pause
                                    },
                                    14.,
                                    ON_BRAND,
                                )
                            })),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                row()
                                    .gap_2()
                                    .test_id("voice-bar-jump")
                                    .on_press(move || {
                                        jump.set(Some(id));
                                        b.dispatch(Cmd::SelectMessage(Some(id)));
                                    })
                                    .child(
                                        text(format!("语音 · {sender}"))
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ACCENT)
                                            .flex_1()
                                            .truncate(),
                                    )
                                    .child(
                                        text(move || {
                                            format!(
                                                "{} / {}",
                                                time(self.position.get()),
                                                time(self.duration.get())
                                            )
                                        })
                                        .text_size(px(12.))
                                        .text_color(MUTED)
                                        .flex_none(),
                                    ),
                            )
                            .child(
                                view()
                                    .h(px(12.))
                                    .justify_center()
                                    .label("语音播放进度")
                                    .test_id("voice-bar-seek")
                                    .on_layout(move |bounds: &Bounds<Points>| {
                                        width.replace(bounds.size.width.0);
                                    })
                                    .on_press(move |e: &PressEvent| {
                                        let w = width.get();
                                        let d = self.duration.get_untracked();
                                        if w > 0. && !d.is_zero() {
                                            let fraction = (e.position.x.0 / w).clamp(0., 1.);
                                            self.player.with(|p| {
                                                if let Some(p) = p.as_ref() {
                                                    p.seek(d.mul_f32(fraction));
                                                }
                                            });
                                        }
                                    })
                                    .child(
                                        view()
                                            .h(px(3.))
                                            .rounded_full()
                                            .bg(FIELD)
                                            .overflow_hidden()
                                            .child(view().h_full().bg(BRAND).w(move || {
                                                let ratio = self.position.get().as_secs_f32()
                                                    / self.duration.get().as_secs_f32().max(0.001);
                                                percentage(ratio.min(1.))
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        icon_btn(Icon::Close, "停止播放语音", move || {
                            self.selected.set(None);
                        })
                        .test_id("voice-bar-close"),
                    ),
            )
        })
        .into_element()
    }

    pub(super) fn card(self, b: Bridge, id: i64, file: i32, path: &str, seconds: u32) -> View {
        let source = Playback {
            id,
            file,
            path: path.into(),
            seconds,
        };
        let active = computed(move || {
            self.selected
                .with(|s| s.as_ref().is_some_and(|s| s.id == id && s.file == file))
        });
        let toggle = move || {
            if !active.get_untracked() {
                self.failed.set(None);
                self.selected.set(Some(source.clone()));
            } else {
                self.player.with(|p| {
                    if let Some(p) = p {
                        if self.paused.get_untracked() {
                            p.play()
                        } else {
                            p.pause()
                        }
                    }
                });
            }
        };
        let width = stored(0.0f32);
        row()
            .min_w(px(192.))
            .gap_2()
            .py_1()
            .items_center()
            .child(
                view()
                    .w(px(40.))
                    .h(px(40.))
                    .flex_none()
                    .rounded_full()
                    .bg(BRAND)
                    .items_center()
                    .justify_center()
                    .test_id(&format!("voice-toggle-{id}"))
                    .label(move || {
                        if active.get() && !self.paused.get() {
                            "暂停语音"
                        } else {
                            "播放语音"
                        }
                    })
                    .on_press(toggle)
                    .child(dynamic(move || {
                        icon_sized(
                            if active.get() && !self.paused.get() {
                                Icon::Pause
                            } else {
                                Icon::Play
                            },
                            18.,
                            ON_BRAND,
                        )
                    })),
            )
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        text(move || {
                            if active.get() {
                                format!(
                                    "{} / {}",
                                    time(self.position.get()),
                                    time(self.duration.get())
                                )
                            } else if self.failed.get() == Some((id, file)) {
                                "系统无法播放此语音".into()
                            } else {
                                format!("语音消息 · {}", time(Duration::from_secs(seconds.into())))
                            }
                        })
                        .text_size(px(13.))
                        .text_color(INK)
                        .truncate(),
                    )
                    .child(
                        view()
                            .h(px(20.))
                            .justify_center()
                            .label("语音进度")
                            .test_id(&format!("voice-seek-{id}"))
                            .on_layout(move |bounds: &Bounds<Points>| {
                                width.replace(bounds.size.width.0);
                            })
                            .on_press(move |e: &PressEvent| {
                                let w = width.get();
                                let d = self.duration.get_untracked();
                                if active.get_untracked() && w > 0. && !d.is_zero() {
                                    let fraction = (e.position.x.0 / w).clamp(0., 1.);
                                    self.player.with(|p| {
                                        if let Some(p) = p.as_ref() {
                                            p.seek(d.mul_f32(fraction));
                                        }
                                    });
                                }
                            })
                            .child(
                                view()
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(FIELD)
                                    .overflow_hidden()
                                    .child(view().h_full().bg(BRAND).w(move || {
                                        let ratio = if active.get() {
                                            self.position.get().as_secs_f32()
                                                / self.duration.get().as_secs_f32().max(0.001)
                                        } else {
                                            0.
                                        };
                                        percentage(ratio.min(1.))
                                    })),
                            ),
                    ),
            )
            .child(when(
                move || {
                    self.failed.get() == Some((id, file))
                        && b.read(D::TIMELINE | D::ACTIVE_CHAT, |s| {
                            s.can_export_media(Some(id))
                        })
                },
                move || button("系统打开", move || select(b, id, Action::OpenExternal)),
            ))
    }
}
