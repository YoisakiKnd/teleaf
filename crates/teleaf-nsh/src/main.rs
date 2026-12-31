#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    // Package checks and CLI metadata must work without a display, account or session lock.
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("Teleaf {}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0);
        }
        Some("--help" | "-h") => {
            println!(
                "Teleaf — 原生轻量 Telegram 桌面客户端\n\n\
                 用法：teleaf [选项]\n  \
                 --demo       离线演示，不读取账号配置\n  \
                 --check      检查随附 TDLib 能否加载，不登录或打开数据库\n  \
                 --version    显示版本\n  \
                 --help       显示帮助\n\n\
                 终端 TUI 版本请下载并运行 `teleaf-tui`。"
            );
            std::process::exit(0);
        }
        Some("--check") => match teleaf_core::tdlib::runtime_info() {
            Ok((version, path)) => {
                println!(
                    "Teleaf {}\nTDLib {version}\n{}",
                    env!("CARGO_PKG_VERSION"),
                    path.display()
                );
                std::process::exit(0);
            }
            Err(error) => {
                eprintln!("Teleaf: {error}");
                std::process::exit(1);
            }
        },
        _ => {}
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
