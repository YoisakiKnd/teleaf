use super::*;

pub fn mark(size: f32) -> View {
    view()
        .w(px(size))
        .h(px(size))
        .flex_none()
        .rounded(px(size * 0.31))
        .bg(BRAND)
        .items_center()
        .justify_center()
        .child(icon_sized(Icon::Leaf, size * 0.73, ON_BRAND))
}

pub fn connection(b: Bridge) -> View {
    row().gap(px(5.)).min_w(px(0.)).child(dynamic(move || {
        b.read(D::CONNECTION | D::AUTH, |s| {
            let label = if s.demo {
                "离线演示"
            } else {
                &s.connection_label
            };
            row()
                .gap(px(5.))
                .min_w(px(0.))
                .child(
                    view()
                        .w(px(6.))
                        .h(px(6.))
                        .flex_none()
                        .rounded_full()
                        .bg(if s.demo {
                            MUTED
                        } else if label == "在线" {
                            ONLINE
                        } else {
                            PEER_COLORS[1]
                        }),
                )
                .child(note(label).truncate())
        })
    }))
}

// GTK's decoration layout can put buttons on either side, or neither.
pub(super) fn title_width() -> f32 {
    let controls = nsh_core::element::desktop::title_bar();
    columns::available() - controls.left.0 - controls.right.0
}

// Keep the OS caption buttons and app actions in a single drag strip.
// The chat, list and composer can resize underneath without remounting it.
pub fn title(
    b: Bridge,
    desktop: DesktopWindow,
    active: Memo<Option<i64>>,
    overlay: Memo<bool>,
) -> impl IntoElement {
    window_bar(
        44.,
        view()
            .test_id("workspace-bar")
            .gap_1()
            .child(mark(24.))
            .child(when(
                || title_width() >= 200.,
                || heading("Teleaf").text_size(px(15.)).ml_1(),
            ))
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .ml_2()
                    .child(when(|| title_width() >= 360., move || connection(b))),
            )
            .child(when(
                move || active.get().is_some() && overlay.get() && title_width() >= 390.,
                move || {
                    row()
                        .h(px(29.))
                        .px_3()
                        .rounded_full()
                        .bg(PANEL)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .role(AccessibilityRole::Button)
                        .label("全局搜索")
                        .on_press(move || b.dispatch(Cmd::OpenQuickSwitcher))
                        .test_id("window-search")
                        .child(icon_sized(Icon::Search, 15., MUTED))
                        .child(note("全局搜索"))
                },
            ))
            .child(
                icon_btn(Icon::Settings, "设置", move || {
                    b.dispatch(Cmd::OpenStorageStats)
                })
                .test_id("settings-open"),
            )
            .child(
                desktop
                    .pin
                    .map(|_| view().w(px(1.)).h(px(16.)).bg(DIVIDER).mx_1()),
            )
            .child(desktop.pin.map(window_pin)),
    )
    .bg(FIELD)
    .border_b_1()
    .border_b_color(DIVIDER)
}

pub(super) const TOOLBAR_HEIGHT: f32 = 52.;

pub fn toolbar(inner: View) -> AnyElement {
    if use_context::<DesktopWindow>().is_none() {
        return header_bar(inner).into_element();
    }
    inner
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .h(px(TOOLBAR_HEIGHT))
        .flex_none()
        .min_w(px(0.))
        .bg(PANEL)
        .border_b_1()
        .border_b_color(DIVIDER)
        .into_element()
}

pub fn welcome(b: Bridge, pattern: Signal<bool>) -> View {
    if use_context::<DesktopWindow>().is_none() {
        return view()
            .flex_1()
            .bg(BG)
            .child(when(move || pattern.get(), wallpaper))
            .child(header_bar(view()))
            .child(
                view().flex_1().items_center().justify_center().child(
                    text("选择一个会话开始聊天")
                        .text_size(px(13.))
                        .text_color(PILL_INK)
                        .px_4()
                        .py_2()
                        .rounded_full()
                        .bg(PILL_BG),
                ),
            );
    }
    view()
        .flex_1()
        .min_w(px(0.))
        .bg(BG)
        .items_center()
        .justify_center()
        .test_id("welcome")
        .child(when(move || pattern.get(), wallpaper))
        .child(
            view()
                .items_center()
                .gap_2()
                .child(mark(64.).shadow_sm())
                .child(heading("Teleaf").text_size(px(25.)).mt_2())
                .child(
                    text("从左侧选择会话，或搜索聊天记录")
                        .text_size(px(14.))
                        .text_color(MUTED),
                )
                .child(
                    row()
                        .mt_3()
                        .rounded_full()
                        .bg(PANEL)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .px_4()
                        .h(px(42.))
                        .on_press(move || b.dispatch(Cmd::OpenQuickSwitcher))
                        .test_id("welcome-search")
                        .child(icon_sized(Icon::Search, 17., ACCENT))
                        .child(text("搜索会话").text_color(ACCENT).text_size(px(14.)))
                        .child(note(if cfg!(target_os = "macos") {
                            "⌘ K"
                        } else {
                            "Ctrl K"
                        })),
                ),
        )
}
