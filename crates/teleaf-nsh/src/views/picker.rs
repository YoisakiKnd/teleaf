//! The picker belongs to the room. Both presentations share one editor
//! and one mounted picker so changing layout keeps the query and scroll position.
use super::*;
use std::time::Duration;
use teleaf_core::stickers::Tab;

pub(super) const WIDTH: f32 = 344.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Preview,
    Floating,
    Sidebar,
}

#[derive(Clone, Copy)]
pub(super) struct Picker {
    b: Bridge,
    pub input: ElementRef,
    pub composer_height: Signal<f32>,
    available: Signal<(f32, f32)>,
    emoji: Signal<bool>,
    stickers: Memo<bool>,
    open: Memo<bool>,
    mode: Signal<Mode>,
    inline_width: Memo<f32>,
    over_button: Signal<bool>,
    over_panel: Signal<bool>,
}

impl Picker {
    pub fn new(
        b: Bridge,
        emoji: Signal<bool>,
        mode: Signal<Mode>,
        inline_width: Memo<f32>,
    ) -> Self {
        let available = signal((0., 0.));
        let stickers = computed(move || b.read(D::OVERLAY, |s| s.sticker_picker));
        let panel = Self {
            b,
            input: element_ref(),
            composer_height: signal(60.),
            available,
            emoji,
            stickers,
            open: computed(move || emoji.get() || stickers.get()),
            mode,
            inline_width,
            over_button: signal(false),
            over_panel: signal(false),
        };
        // The effect owns the one-shot timer. Leaving the button cancels a
        // pending preview. Allow a short crossing to the floating card.
        effect(move || {
            let button = panel.over_button.get();
            let inside = panel.over_panel.get();
            if button && !panel.open.get_untracked() {
                set_timeout(Duration::from_millis(180), move || {
                    if panel.over_button.get_untracked()
                        && !panel.open.get_untracked()
                        && b.read(D::default(), |s| s.active_overlay().is_none())
                    {
                        batch(|| {
                            mode.set(Mode::Preview);
                            emoji.set(true);
                        });
                    }
                });
            } else if !button && !inside && mode.get_untracked() == Mode::Preview {
                set_timeout(Duration::from_millis(240), move || {
                    if mode.get_untracked() == Mode::Preview
                        && !panel.over_button.get_untracked()
                        && !panel.over_panel.get_untracked()
                    {
                        panel.close();
                    }
                });
            }
        });
        panel
    }

    pub fn close(self) {
        batch(|| {
            self.emoji.set(false);
            if self.stickers.get_untracked() {
                overlays::dismiss(self.b, Layer::Stickers);
            }
        });
    }

    pub fn trigger(self) -> View {
        let control = icon_btn_state(
            Icon::Smile,
            "表情、贴纸与 GIF",
            move || self.open.get(),
            move || {
                if self.open.get_untracked() && self.mode.get_untracked() == Mode::Sidebar {
                    self.close();
                } else {
                    batch(|| {
                        self.mode.set(Mode::Sidebar);
                        if !self.stickers.get_untracked() {
                            self.emoji.set(true);
                        }
                    });
                }
            },
        )
        .test_id("emoji");
        if nsh_core::element::os().is_desktop() {
            control
                .on_mouse_enter(move |_: &MouseEvent| self.over_button.set(true))
                .on_mouse_leave(move |_: &MouseEvent| self.over_button.set(false))
        } else {
            control
        }
    }

    pub fn layout(self, conversation: View, selection: Memo<bool>) -> View {
        let shown = computed(move || self.open.get() && !selection.get());
        view()
            .flex_1()
            .min_h(px(0.))
            .flex_row()
            .overflow_hidden()
            .on_layout(move |r: &Bounds<Points>| {
                self.available.set((r.size.width.0, r.size.height.0))
            })
            .child(conversation)
            .child(when(
                move || {
                    shown.get() && self.inline_width.get() == 0. && self.mode.get() != Mode::Preview
                },
                move || {
                    view()
                        .absolute()
                        .top(px(chrome::TOOLBAR_HEIGHT))
                        .left_0()
                        .right_0()
                        .bottom(move || px(self.composer_height.get()))
                        .bg(nsh_core::color::rgba(0x0c1d151a))
                        .test_id("picker-backdrop")
                        .on_press(move || self.close())
                },
            ))
            .child(when(move || shown.get(), move || self.panel()))
    }

    fn panel(self) -> View {
        cleanup(move || self.over_panel.set(false));
        view()
            .test_id("picker")
            .flex_none()
            .bg(PANEL)
            .p_2()
            .overflow_hidden()
            .style_with(move |s| {
                let (width, height) = self.available.get();
                let room = (height - chrome::TOOLBAR_HEIGHT - self.composer_height.get()).max(0.);
                let inline = self.inline_width.get();
                if inline > 0. {
                    s.w(px(inline)).border_l_1().border_l_color(DIVIDER)
                } else if self.mode.get() == Mode::Sidebar {
                    s.absolute()
                        .right_0()
                        .top(px(chrome::TOOLBAR_HEIGHT))
                        .w(px(WIDTH.min(width)))
                        .h(px(room))
                        .border_l_1()
                        .border_l_color(DIVIDER)
                        .shadow_md()
                } else {
                    // Follow the composer's 760 pt maximum width on large displays.
                    let inset = ((width - composer::MAX_WIDTH) * 0.5).max(8.);
                    s.absolute()
                        .right(px(inset))
                        .bottom(px(self.composer_height.get() + 4.))
                        .w(px(WIDTH.min((width - 16.).max(0.))))
                        .h(px((room - 12.).clamp(0., 392.)))
                        .border_1()
                        .border_color(DIVIDER)
                        .rounded_2xl()
                        .shadow_lg()
                }
            })
            .on_mouse_enter(move |_: &MouseEvent| self.over_panel.set(true))
            .on_mouse_leave(move |_: &MouseEvent| self.over_panel.set(false))
            .on_press(move || {
                if self.mode.get_untracked() == Mode::Preview {
                    self.mode.set(Mode::Floating);
                }
            })
            .child(self.tabs())
            .child(when(
                move || self.stickers.get(),
                move || stickers::panel(self.b),
            ))
            .child(when(move || self.emoji.get(), move || self.grid()))
    }

    fn tabs(self) -> AnyElement {
        let b = self.b;
        let promote = move || {
            if self.mode.get_untracked() == Mode::Preview {
                self.mode.set(Mode::Floating);
            }
        };
        let switch = move |tab| {
            batch(|| {
                promote();
                self.emoji.set(false);
                if !self.stickers.get_untracked() {
                    b.dispatch(Cmd::OpenStickers);
                }
                b.dispatch(Cmd::SelectStickerTab(tab));
            })
        };
        let gif = computed(move || b.read(D::OVERLAY, |s| s.sticker_panel.tab == Tab::Gifs));
        dynamic(move || {
            let gif = gif.get();
            let sidebar = self.mode.get() == Mode::Sidebar;
            row()
                .gap(px(2.))
                .flex_none()
                .border_b_1()
                .border_b_color(DIVIDER)
                .child(underline_tab("Emoji", self.emoji.get(), move || {
                    batch(|| {
                        promote();
                        self.close();
                        self.emoji.set(true);
                    })
                }))
                .child(underline_tab(
                    "贴纸",
                    self.stickers.get() && !gif,
                    move || switch(Tab::Recent),
                ))
                .child(underline_tab(
                    "GIF",
                    self.stickers.get() && gif,
                    move || switch(Tab::Gifs),
                ))
                .child(view().flex_1())
                .child(
                    icon_btn(
                        if sidebar {
                            Icon::Float
                        } else {
                            Icon::DockRight
                        },
                        if sidebar {
                            "切换为悬浮面板"
                        } else {
                            "展开到右侧栏"
                        },
                        move || {
                            self.mode.set(if sidebar {
                                Mode::Floating
                            } else {
                                Mode::Sidebar
                            })
                        },
                    )
                    .test_id("picker-layout"),
                )
                .child(
                    icon_btn(Icon::Close, "关闭表情面板", move || self.close())
                        .test_id("close-picker"),
                )
        })
        .into_element()
    }

    fn grid(self) -> impl IntoElement {
        let mut labels = nsh_base::EmojiGroupLabels::default();
        labels.recent = Some("常用".into());
        labels.smileys_emotion = Some("笑脸与情感".into());
        labels.people_body = Some("人物与手势".into());
        labels.animals_nature = Some("动物与自然".into());
        labels.food_drink = Some("食物与饮品".into());
        labels.travel_places = Some("旅行与地点".into());
        labels.activities = Some("活动".into());
        labels.objects = Some("物品".into());
        labels.symbols = Some("符号".into());
        labels.flags = Some("旗帜".into());
        nsh_base::emoji_picker()
            .flex_1()
            .columns(8u32)
            .emoji_version("15.1")
            .group_labels(labels)
            .group_style(|s| {
                s.px_2()
                    .pt_2()
                    .pb_1()
                    .text_color(MUTED)
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
            })
            .item_class("flex-1 h-10 items-center justify-center rounded-lg hover:bg-black/5 dark:hover:bg-white/10 focus:bg-black/5 dark:focus:bg-white/10")
            .item_style(|s| s.text_size(px(21.)))
            .search_bar_style(|s| {
                s.flex_row()
                    .items_center()
                    .my_2()
                    .px_3()
                    .gap_2()
                    .h(px(34.))
                    .bg(FIELD)
                    .rounded_full()
            })
            .search_prefix(icon_sized(Icon::Search, 16., MUTED))
            .search_style(|s| s.flex_1().text_color(INK).text_size(px(13.5)))
            .placeholder("搜索表情")
            .accessibility_label("表情列表")
            .search_accessibility_label("搜索表情")
            .empty(note("没有匹配的表情，试试英文关键词").self_center().py_4())
            .recent(
                ["👍", "❤️", "🎉", "😊", "🔥", "👏", "😂", "🙏"]
                    .map(Into::into)
                    .to_vec(),
            )
            .on_cancel(move || self.close())
            .on_select(move |e: &nsh_base::EmojiPickerEvent| {
                if let nsh_base::EmojiPickerEvent::Select(glyph, ..) = e {
                    if self.inline_width.get_untracked() == 0. {
                        self.close();
                    }
                    self.input.focus();
                    self.input.insert_text(glyph.to_string());
                }
            })
    }
}
