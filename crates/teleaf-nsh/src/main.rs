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
                 --demo               离线演示，不读取账号配置\n  \
                 --check              检查随附 TDLib 能否加载，不登录或打开数据库\n  \
                 --test-notification  测试并修复系统桌面通知，无需登录\n  \
                 --version            显示版本\n  \
                 --help               显示帮助\n\n\
                 终端 TUI 版本请下载并运行 `teleaf-tui`。"
            );
            std::process::exit(0);
        }
        Some("--dismiss-notification") => {
            std::process::exit(0);
        }
        Some("--test-notification") => {
            #[cfg(target_os = "windows")]
            match teleaf_nsh::win_notify::send_test_notification(None) {
                Ok(backend) => {
                    println!("通知测试已发送（{backend}）");
                    std::process::exit(0);
                }
                Err(error) => {
                    eprintln!("Teleaf: {error}");
                    std::process::exit(1);
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                println!("请启动 Teleaf 并在“设置 -> 消息提醒 -> 发送测试通知”中测试系统通知。");
                std::process::exit(0);
            }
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
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut options = platform::AppOptions {
        title: "Teleaf".into(),
        app_id: teleaf_nsh::win_notify::APP_ID.into(),
        size: teleaf_nsh::INITIAL_SIZE,
        ..Default::default()
    };
    #[cfg(target_os = "windows")]
    {
        let demo = std::env::args_os().any(|arg| arg == "--demo");
        let toast_activated = std::env::args_os().any(|arg| arg == "-ToastActivated");
        let custom_data_dir = std::env::var_os("TG_DATA_DIR").is_some_and(|v| !v.is_empty());
        options.icon = teleaf_nsh::win_notify::prepare_startup(demo);
        options.single_instance = !demo && !toast_activated && !custom_data_dir;
    }
    platform::set_ui_sets(vec![nsh_base::registry()]);
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<teleaf_nsh::App>()),
        options,
    )
}

#[cfg(target_os = "ios")]
fn main() {
    teleaf_nsh::teleaf_ios_main()
}

// AppActivity enters the Android library through Native.runRust.
#[cfg(target_os = "android")]
fn main() {}
