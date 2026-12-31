use super::*;
use nsh_core::platform::Appearance;
use teleaf_core::config::Preferences;

mod pages;

#[derive(Clone, Copy)]
pub struct Options {
    theme: Signal<Appearance>,
    pub wallpaper: Signal<bool>,
    scale: MessageScale,
    pub docked: Signal<bool>,
    pub sidebar_share: Signal<u16>,
    desktop: Option<DesktopWindow>,
}

impl Options {
    pub fn load(b: Bridge) -> Self {
        let prefs = b.read(D::default(), |s| {
            s.preference_dir
                .as_deref()
                .map(Preferences::load_at)
                .unwrap_or_default()
        });
        // Older versions shared the theme field with the terminal palette.
        let theme = signal(match prefs.native_theme.or(prefs.theme).as_deref() {
            Some("dark") => Appearance::Dark,
            Some("light") => Appearance::Light,
            _ => Appearance::System,
        });
        effect(move || set_color_scheme(theme.get()));
        let wallpaper = signal(prefs.chat_wallpaper.unwrap_or(true));
        let scale = MessageScale(signal(prefs.message_scale.unwrap_or(100).clamp(90, 130)));
        provide_context(scale);
        // The previous sidebar_docked=false was also written just by pinning
        // the window. It isn't an opt-out from automatic split layout.
        let docked = signal(prefs.sidebar_auto_split.unwrap_or(true));
        let sidebar_share = signal(prefs.sidebar_share.unwrap_or(columns::DEFAULT_SHARE));
        let desktop = use_context::<DesktopWindow>();
        if let Some(DesktopWindow { pin }) = desktop {
            if let Some(pinned) = pin {
                pinned.set(prefs.window_pinned.unwrap_or(true));
            }
            // Toolbar, drawer and preferences operate on the same window.
            let last = stored((pin.map(|p| p.get_untracked()), docked.get_untracked()));
            effect(move || {
                let next = (pin.map(|p| p.get()), docked.get());
                if last.get() != next {
                    last.replace(next);
                    save(
                        b,
                        Preferences {
                            window_pinned: next.0,
                            sidebar_auto_split: Some(next.1),
                            ..Default::default()
                        },
                    );
                }
            });
        }
        Self {
            theme,
            wallpaper,
            scale,
            docked,
            sidebar_share,
            desktop,
        }
    }
}

pub(super) fn save(b: Bridge, patch: Preferences) {
    if let Err(error) = b.read(D::default(), |s| {
        if !s.demo
            && let Some(dir) = &s.preference_dir
        {
            return patch.save(dir);
        }
        Ok(())
    }) {
        b.error
            .set(Some(format!("本次更改仅在当前会话生效：{error}")));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Appearance,
    Notifications,
    Storage,
    Network,
    Account,
    Shortcuts,
    About,
}

impl Page {
    const ALL: [Self; 7] = [
        Self::Appearance,
        Self::Notifications,
        Self::Storage,
        Self::Network,
        Self::Account,
        Self::Shortcuts,
        Self::About,
    ];
    fn title(self, lang: teleaf_core::i18n::Lang) -> &'static str {
        use teleaf_core::i18n::tr;
        match self {
            Self::Appearance => tr(lang, "appearance"),
            Self::Notifications => tr(lang, "notifications_privacy"),
            Self::Storage => tr(lang, "storage"),
            Self::Network => tr(lang, "network"),
            Self::Account => tr(lang, "account"),
            Self::Shortcuts => tr(lang, "shortcuts"),
            Self::About => tr(lang, "about"),
        }
    }

    fn meta(self) -> (&'static str, &'static str, Icon, usize, &'static str) {
        match self {
            Self::Appearance => (
                "general",
                "外观与窗口",
                Icon::Palette,
                3,
                "界面主题 浅色 深色 跟随系统 宽屏自动分栏 固定会话侧栏 聊天背景图案 壁纸 消息字号 字体大小",
            ),
            Self::Notifications => (
                "notifications",
                "通知与隐私",
                Icon::Bell,
                0,
                "消息通知 消息提醒 隐藏消息正文 内容预览",
            ),
            Self::Storage => (
                "storage",
                "数据与存储",
                Icon::Folder,
                5,
                "清理缓存 下载目录 文件夹 空间 并行 并发 加速 视频",
            ),
            Self::Network => (
                "proxy-open",
                "网络与代理",
                Icon::Proxy,
                4,
                "连接 socks5 http mtproto 测速",
            ),
            Self::Account => (
                "account",
                "账号与登录",
                Icon::User,
                2,
                "api 凭据 退出登录 账户 数据目录",
            ),
            Self::Shortcuts => ("shortcuts", "快捷键", Icon::Help, 1, "键盘 使用指南 帮助"),
            Self::About => (
                "about",
                "关于 Teleaf",
                Icon::Details,
                5,
                "版本 开源 许可 github tdlib",
            ),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Navigation {
    page: Signal<Option<Page>>,
    query: Signal<String>,
    wide: Memo<bool>,
}
impl Navigation {
    pub fn new(b: Bridge) -> Self {
        let page = signal(None);
        let query = signal(String::new());
        // Settings has its own minimum for the category list and forms.
        let wide = computed(|| columns::available() >= COMPACT);
        effect(move || {
            if !b.read(D::OVERLAY, |s| s.show_settings) {
                page.set(None);
                query.set(String::new());
            }
        });
        Self { page, query, wide }
    }
    pub fn back(self, b: Bridge) {
        if b.read(D::default(), |s| s.proxy.open) {
            overlays::dismiss(b, Layer::Proxy);
        } else if b.read(D::default(), |s| s.parity.storage_confirmation) {
            b.action(Action::CancelStorage);
        } else if !self.wide.get_untracked() && self.page.get_untracked().is_some() {
            self.page.set(None);
        } else if !self.query.get_untracked().is_empty() {
            self.query.set(String::new());
        } else {
            overlays::dismiss(b, Layer::Settings);
        }
    }
    fn select(self, b: Bridge, page: Page) {
        batch(|| {
            if b.read(D::default(), |s| s.parity.storage_confirmation) {
                b.action(Action::CancelStorage);
            }
            if b.read(D::default(), |s| s.proxy.open) {
                if page == Page::Network {
                    return;
                }
                b.action(Action::Cancel);
            }
            if page == Page::Network {
                b.dispatch(Cmd::OpenProxySettings);
            } else {
                match page {
                    Page::Account => {
                        b.dispatch(Cmd::LoadProfile);
                        b.dispatch(Cmd::LoadAccounts);
                    }
                    Page::Notifications => {
                        b.dispatch(Cmd::LoadSecurityCenter);
                    }
                    _ => {}
                }
                self.page.set(Some(page));
            }
        });
    }
}

pub fn dialog(b: Bridge, opts: Options, nav: Navigation) -> Dialog {
    let proxy = b.read(D::default(), |s| s.proxy.open);
    let current = computed(move || {
        if proxy {
            Some(Page::Network)
        } else {
            nav.page
                .get()
                .or_else(|| nav.wide.get().then_some(Page::Appearance))
        }
    });
    let back = move || nav.back(b);
    let top = window_bar(
        52.,
        view()
            .child(dynamic(move || {
                let nested = !nav.wide.get() && current.get().is_some();
                let lang = b.read(D::SETTINGS, |s| s.language);
                row()
                    .flex_1()
                    .child(if nested || proxy {
                        icon_btn(Icon::Back, "返回设置", back).test_id(if proxy {
                            "dismiss"
                        } else {
                            "settings-up"
                        })
                    } else {
                        icon_btn(Icon::Close, "关闭设置", move || {
                            overlays::dismiss(b, Layer::Settings)
                        })
                        .test_id("back-settings")
                    })
                    .child(
                        heading(if nested {
                            current.get().unwrap().title(lang)
                        } else {
                            teleaf_core::i18n::tr(lang, "settings")
                        })
                        .flex_1()
                        .truncate(),
                    )
            }))
            .child(when(
                move || proxy || (!nav.wide.get() && current.get().is_some()),
                move || {
                    icon_btn(Icon::Close, "关闭设置", move || {
                        b.dispatch(Cmd::CloseOverlays)
                    })
                    .test_id("back-settings")
                },
            )),
    )
    .bg(PANEL)
    .border_b_1()
    .border_b_color(DIVIDER);
    let ime = use_context::<Ime>();
    nsh_base::dialog()
        .presentation(ModalPresentation::FullScreen)
        .animation(ModalAnimation::None)
        .close_on_escape(false)
        .on_cancel(move || {
            if !ime.is_some_and(|ime| ime.0.get_untracked()) {
                back();
            }
        })
        .child(
            keyboard_avoiding_view()
                .justify_center()
                .items_center()
                .bg(nsh_core::color::rgba(0x08120f70))
                .child(when(
                    move || nav.wide.get(),
                    move || {
                        view()
                            .absolute()
                            .inset_0()
                            .test_id("settings-backdrop")
                            .on_press(back)
                    },
                ))
                .child(
                    view()
                        .test_id("settings")
                        .w_full()
                        .h_full()
                        .overflow_hidden()
                        .style_with(move |s| {
                            if nav.wide.get() {
                                let height = window().height.0;
                                let margin = (height - 480.).clamp(0., 64.);
                                s.max_w(px((columns::available() - 40.).min(880.)))
                                    .max_h(px((height - margin).min(760.)))
                                    .rounded_2xl()
                                    .shadow_lg()
                            } else {
                                s
                            }
                        })
                        .bg(FIELD)
                        .text_color(INK)
                        .text_size(px(14.))
                        .child(top)
                        .child(dynamic(move || {
                            b.error
                                .get()
                                .or_else(|| {
                                    b.read(D::NOTICE, |s| {
                                        let msg = s.notice.as_deref().filter(|_| s.notice_error)?;
                                        if s.proxy.status.as_deref() == Some(msg) {
                                            // The open proxy panel already shows this error.
                                            (!proxy).then(|| proxy::status_text(msg).to_owned())
                                        } else {
                                            Some(msg.to_owned())
                                        }
                                    })
                                })
                                .map(|msg| note(msg).text_color(DANGER).px_4().py_2())
                        }))
                        .child(
                            view()
                                .flex_1()
                                .min_h(px(0.))
                                .flex_row()
                                .child(dynamic(move || {
                                    (nav.wide.get() || current.get().is_none())
                                        .then(|| navigation(b, opts, nav, current))
                                }))
                                .child(dynamic(move || {
                                    let page = current.get()?;
                                    Some(pages::detail(b, opts, page, nav.wide.get()))
                                })),
                        ),
                ),
        )
}

fn navigation(b: Bridge, opts: Options, nav: Navigation, current: Memo<Option<Page>>) -> View {
    let wide = nav.wide.get_untracked();
    let pane = if wide {
        view()
            .w(px(238.))
            .flex_none()
            .bg(PANEL)
            .border_r_1()
            .border_r_color(DIVIDER)
    } else {
        view().flex_1()
    };
    pane.test_id("settings-index")
        .child(
            row()
                .mx_3()
                .my_3()
                .px_3()
                .h(px(38.))
                .rounded_xl()
                .bg(if wide { FIELD } else { PANEL })
                .child(icon_sized(Icon::Search, 16., MUTED))
                .child(
                    bare_field("搜索设置")
                        .flex_1()
                        .min_w(px(0.))
                        .px_0()
                        .py_0()
                        .test_id("settings-search")
                        .max_length(48)
                        .value(move || nav.query.get())
                        .on_change(move |q: &str| nav.query.set(q.into())),
                )
                .child(when(
                    move || !nav.query.get().is_empty(),
                    move || {
                        icon_btn(Icon::Close, "清除搜索", move || {
                            nav.query.set(String::new())
                        })
                        .w(px(24.))
                        .h(px(28.))
                        .test_id("clear-settings-search")
                    },
                )),
        )
        .child(scroll().flex_1().child(dynamic(move || {
            let search = nav.query.get().trim().to_lowercase();
            let lang = b.read(D::SETTINGS, |s| s.language);
            let mut items = view().px_3().pb_4().gap_3();
            if search.is_empty() {
                items = items.child(
                    row()
                        .bg(PANEL)
                        .rounded_2xl()
                        .p_3()
                        .gap_3()
                        .child(chrome::mark(if wide { 40. } else { 52. }))
                        .child(
                            view()
                                .flex_1()
                                .gap_1()
                                .child(heading("Teleaf").text_size(px(18.)))
                                .child(chrome::connection(b)),
                        ),
                );
            }
            let mut found = false;
            for group in Page::ALL.chunks(4) {
                let mut block = view().rounded_2xl().bg(PANEL).overflow_hidden();
                let mut count = 0;
                for &page in group {
                    let (id, zh_title, glyph, color, keywords) = page.meta();
                    let title = page.title(lang);
                    let pin_match = page == Page::Appearance
                        && opts.desktop.is_some_and(|d| d.pin.is_some())
                        && "窗口始终置顶".contains(&search);
                    if !pin_match
                        && !title.to_lowercase().contains(&search)
                        && !zh_title.to_lowercase().contains(&search)
                        && !keywords.contains(&search)
                    {
                        continue;
                    }
                    if count > 0 && !wide {
                        block = block.child(view().h(px(1.)).ml(px(56.)).bg(DIVIDER));
                    }
                    let selected = move || wide && current.get() == Some(page);
                    let mut entry = row()
                        .px_3()
                        .gap_3()
                        .h(px(if wide { 48. } else { 54. }))
                        .test_id(id)
                        .label(title)
                        .role(AccessibilityRole::Button)
                        .bg(move || if selected() { ACTIVE } else { PANEL })
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .active(|s| s.bg(ACTIVE))
                        .on_press(move || nav.select(b, page))
                        .child(
                            view()
                                .w(px(30.))
                                .h(px(30.))
                                .flex_none()
                                .rounded_lg()
                                .bg(PEER_COLORS[color])
                                .items_center()
                                .justify_center()
                                .child(icon_sized(glyph, 19., AVATAR_INK)),
                        )
                        .child(
                            text(title)
                                .text_color(move || if selected() { ACCENT } else { INK })
                                .font_weight(FontWeight::MEDIUM)
                                .flex_1()
                                .truncate(),
                        );
                    if wide {
                        entry = entry.rounded_xl();
                    } else {
                        entry = entry
                            .child(dynamic(move || summary(b, opts, page).map(note)))
                            .child(icon_sized(Icon::ChevronRight, 15., MUTED));
                    }
                    block = block.child(entry);
                    count += 1;
                    found = true;
                }
                if count > 0 {
                    items = items.child(block);
                }
            }
            if !found {
                items = items.child(note("没有匹配的设置").self_center().mt_4());
            }
            if !wide && search.is_empty() && b.read(D::default(), |s| s.demo) {
                items = items.child(note("演示模式下的更改仅在本次运行生效").self_center());
            }
            items
        })))
}

fn summary(b: Bridge, opts: Options, page: Page) -> Option<String> {
    match page {
        Page::Appearance => Some(
            match opts.theme.get() {
                Appearance::Light => "浅色",
                Appearance::Dark => "深色",
                _ => "跟随系统",
            }
            .into(),
        ),
        Page::Notifications => Some(
            b.read(D::SETTINGS, |s| {
                if !s.notifications.enabled {
                    "已关闭"
                } else if s.notifications.hide_body {
                    "隐藏正文"
                } else {
                    "已开启"
                }
            })
            .into(),
        ),
        Page::Storage => b.read(D::SETTINGS, |s| {
            s.parity
                .storage_size
                .map(teleaf_core::attachments::display_size)
        }),
        Page::Network => Some(
            b.read(D::SETTINGS | D::CONNECTION, |s| {
                if s.proxy.active_summary().is_some() {
                    "已启用代理"
                } else {
                    "直连"
                }
            })
            .into(),
        ),
        Page::About => Some(env!("CARGO_PKG_VERSION").into()),
        _ => None,
    }
}
