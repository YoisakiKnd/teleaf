//! Teleaf Native Shell frontend.
pub mod bridge;
mod components;
pub mod host;
pub mod push_bridge;
#[cfg(test)]
mod tests;
mod theme;
mod views;
pub mod win_notify;

use nsh_core::prelude::*;

#[native_module("teleaf-nsh")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

// Generated runners own these symbols. Only export them for custom hosts.
#[cfg(all(feature = "standalone-mobile", target_os = "android"))]
nsh::ui_sets!(vec![nsh_base::registry(), __nsh_native_module()]);
#[cfg(all(feature = "standalone-mobile", target_os = "android"))]
nsh::main!(nsh::Root::of::<App>().app_id("com.yoisakiknd.teleaf"));

#[cfg(target_os = "ios")]
#[cfg_attr(feature = "standalone-mobile", unsafe(no_mangle))]
pub extern "C" fn teleaf_ios_main() -> ! {
    use nsh_platform_ios as ios;
    ios::set_ui_sets(vec![nsh_base::registry(), __nsh_native_module()]);
    ios::run_app(
        ios::AppSource::Rust(ios::Root::of::<App>().app_id("com.yoisakiknd.teleaf")),
        Default::default(),
    )
}

pub const INITIAL_SIZE: (i32, i32) = (1024, 768);

#[derive(Clone, Copy)]
struct DesktopWindow {
    // GTK 4 leaves stacking to the window manager, even on X11.
    pin: Option<Signal<bool>>,
}

impl DesktopWindow {
    #[cfg(any(test, not(any(target_os = "ios", target_os = "android"))))]
    fn new(linux: bool) -> Self {
        Self {
            pin: (!linux).then(|| signal(true)),
        }
    }
}

#[component]
pub fn App() -> impl IntoElement {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use nsh_core::desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes, WindowLevel};
        let linux = cfg!(target_os = "linux");
        let desktop = DesktopWindow::new(linux);
        let mut bar = TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        bar.height = Some(px(44.));
        let mut attrs = WindowAttributes::default();
        let minimum = if linux { (320., 360.) } else { (380., 520.) };
        attrs.min_size = Some(Some(Size::new(px(minimum.0), px(minimum.1))));
        attrs.title_bar = Some(bar);
        nsh_core::element::desktop::window()
            // Don't replay the last tile's geometry or maximized state over
            // the compositor's initial configure on the next launch.
            .restore_bounds(!linux)
            .default_size(Size::new(
                px(INITIAL_SIZE.0 as f32),
                px(INITIAL_SIZE.1 as f32),
            ))
            .attributes(attrs)
            .attributes(move || {
                let mut level = WindowAttributes::default();
                level.level = desktop.pin.map(|pinned| {
                    if pinned.get() {
                        WindowLevel::Floating
                    } else {
                        WindowLevel::Normal
                    }
                });
                level
            })
            // Start the adaptive workspace at a usable two-column size once,
            // without overwriting the old floating window's saved bounds.
            .id("adaptive-workspace")
            .title("Teleaf")
            .content(move || {
                let win = nsh_core::element::desktop::current_window();
                nsh_core::element::desktop::on_reopen(move || win.focus());
                provide_context(desktop);
                surface()
            })
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        surface()
    }
}

fn surface() -> AnyElement {
    let demo = std::env::args_os().any(|arg| arg == "--demo");
    let attempt = signal(0u64);
    dynamic(move || {
        attempt.get();
        match bridge::CoreBridge::start(demo, None) {
            Ok(bridge) => session(bridge),
            Err(error) => views::startup_error(error, move || {
                attempt.update(|n| *n = n.wrapping_add(1));
            }),
        }
    })
    .into_element()
}

/// Mount in a window's content, or directly on the mobile surface.
pub fn session(bridge: bridge::CoreBridge) -> AnyElement {
    bridge.bind_lifecycle();
    views::app::shell(bridge)
}
