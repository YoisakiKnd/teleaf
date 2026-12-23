#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    // Package checks must work without a display, account or session lock.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check")) {
        match teleaf_core::tdlib::runtime_info() {
            Ok((version, path)) => {
                println!(
                    "Teleaf Native {}\nTDLib {version}\n{}",
                    env!("CARGO_PKG_VERSION"),
                    path.display()
                );
                std::process::exit(0);
            }
            Err(error) => {
                eprintln!("Teleaf Native: {error}");
                std::process::exit(1);
            }
        }
    }
    platform::set_ui_sets(vec![nsh_base::registry()]);
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<teleaf_nsh::App>()),
        platform::AppOptions {
            title: "Teleaf".into(),
            app_id: "com.yoisakiknd.teleaf".into(),
            size: teleaf_nsh::INITIAL_SIZE,
            ..Default::default()
        },
    )
}

#[cfg(target_os = "ios")]
fn main() {
    teleaf_nsh::teleaf_ios_main()
}

// AppActivity enters the Android library through Native.runRust.
#[cfg(target_os = "android")]
fn main() {}
