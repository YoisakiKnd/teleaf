//! Pure-local redacted crash report capture/export and SemVer update checking.
//!
//! Strict privacy guarantees (`MEMORY_BUDGET.md`):
//! - Never writes tokens, passwords, phone numbers, chat IDs, usernames, or message text.
//! - Redacts OS user home paths, long digit sequences, and hex/bearer secrets before writing.
//! - Single bounded file `<data_dir>/crash-last.txt` capped at `MAX_CRASH_REPORT_BYTES`.
use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub const MAX_CRASH_REPORT_BYTES: usize = 16 * 1024;
pub const CRASH_FILE_NAME: &str = "crash-last.txt";
pub const RELEASES_API_URL: &str = "https://api.github.com/repos/YoisakiKnd/teleaf/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/YoisakiKnd/teleaf/releases";

static CRASH_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        current: String,
    },
    Available {
        version: String,
        url: String,
    },
    Error(String),
}

impl UpdateStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Idle => "尚未检查更新".into(),
            Self::Checking => "正在检查最新正式版…".into(),
            Self::UpToDate { current } => format!("已是最新版本（v{current}）"),
            Self::Available { version, .. } => format!("发现新版本：v{version}"),
            Self::Error(msg) => format!("检查更新失败：{msg}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticsState {
    pub update_status: UpdateStatus,
    pub last_exported_report: Option<String>,
    pub last_notification_status: Option<Result<String, String>>,
}

/// Redacts home paths, phone numbers, long numeric IDs, and secret-like tokens.
pub fn sanitize_crash_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_CRASH_REPORT_BYTES));
    let mut s = raw;
    // Strip explicit user home prefixes before scanning tokens.
    let owned;
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
        && let Some(home_str) = home.to_str()
        && !home_str.is_empty()
    {
        owned = s.replace(home_str, "<HOME>");
        s = &owned;
    } else {
        owned = s.to_owned();
        s = &owned;
    }
    // Redact generic /Users/<user>/, /home/<user>/, C:\Users\<user>\ segments.
    let normalized = redact_user_paths(s);
    // Token-level redaction for phone numbers, long digit sequences, and hex/bearer tokens.
    for (idx, line) in normalized.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let mut first_word = true;
        for word in line.split_whitespace() {
            if !first_word {
                out.push(' ');
            }
            first_word = false;
            if looks_sensitive(word) {
                out.push_str("<REDACTED>");
            } else {
                out.push_str(word);
            }
            if out.len() >= MAX_CRASH_REPORT_BYTES {
                break;
            }
        }
        if out.len() >= MAX_CRASH_REPORT_BYTES {
            break;
        }
    }
    if out.len() > MAX_CRASH_REPORT_BYTES {
        let mut end = MAX_CRASH_REPORT_BYTES;
        while end > 0 && !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    out
}

fn redact_user_paths(input: &str) -> String {
    let mut result = input.to_owned();
    for prefix in ["/Users/", "/home/", "C:\\Users\\", "c:\\users\\"] {
        while let Some(pos) = result.find(prefix) {
            let after = pos + prefix.len();
            let rest = &result[after..];
            let sep_len = rest
                .find(['/', '\\', ' ', ':', '\'', '"', ')', ']'])
                .unwrap_or(rest.len());
            if sep_len == 0 || &rest[..sep_len] == "<USER>" {
                // Advance past already-redacted marker by escaping temporary sentinel.
                result.replace_range(pos..after + sep_len, "<HOME_DIR>");
                continue;
            }
            result.replace_range(pos..after + sep_len, "<HOME_DIR>");
        }
    }
    result
}

fn looks_sensitive(word: &str) -> bool {
    let clean =
        word.trim_matches(|c: char| !c.is_alphanumeric() && c != '+' && c != ':' && c != '=');
    let lower = clean.to_ascii_lowercase();
    if lower.starts_with("api_hash=")
        || lower.starts_with("token=")
        || lower.starts_with("password=")
        || lower.starts_with("passcode=")
        || lower.starts_with("authorization:")
        || lower.starts_with("bearer")
    {
        return true;
    }
    let digits = clean.chars().filter(|c| c.is_ascii_digit()).count();
    if digits >= 7
        && clean
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '(' | ')'))
    {
        return true;
    }
    // Long hex or base64-like secret tokens (>= 28 chars of hex/alnum without path slashes)
    if clean.len() >= 28
        && !clean.contains('/')
        && !clean.contains('\\')
        && !clean.contains("::")
        && clean.chars().all(|c| c.is_ascii_hexdigit())
    {
        return true;
    }
    false
}

/// Formats a strictly bounded, privacy-safe crash report payload.
pub fn format_crash_report(version: &str, location: Option<&str>, message: &str) -> String {
    let loc = location
        .map(sanitize_crash_text)
        .unwrap_or_else(|| "<unknown>".into());
    let msg = sanitize_crash_text(message);
    let mut report = format!(
        "Teleaf Redacted Crash Report\nversion: {version}\nos: {}\narch: {}\ntimestamp: {}\nlocation: {loc}\nmessage: {msg}\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        crate::store::unix_now(),
    );
    if report.len() > MAX_CRASH_REPORT_BYTES {
        let mut end = MAX_CRASH_REPORT_BYTES;
        while end > 0 && !report.is_char_boundary(end) {
            end -= 1;
        }
        report.truncate(end);
    }
    report
}

/// Installs the pure-local panic hook once per process.
/// Overwrites `<data_dir>/crash-last.txt` without uploading anything.
pub fn install_crash_hook(data_dir: PathBuf, version: &'static str) {
    if CRASH_DATA_DIR.set(data_dir).is_err() {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dir) = CRASH_DATA_DIR.get() {
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
            let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "panic payload".to_owned()
            };
            let content = format_crash_report(version, location.as_deref(), &message);
            let _ = write_private_file(&dir.join(CRASH_FILE_NAME), content.as_bytes());
        }
        prev(info);
    }));
}

fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Exports the redacted crash report (or a clean health snapshot) to `target_dir`.
/// Never sends anything over the network.
pub fn export_crash_report(
    data_dir: Option<&Path>,
    target_dir: &Path,
    version: &str,
) -> Result<PathBuf, String> {
    let raw = data_dir
        .map(|d| d.join(CRASH_FILE_NAME))
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|s| sanitize_crash_text(&s))
        .unwrap_or_else(|| {
            format_crash_report(
                version,
                None,
                "未检测到上次异常崩溃记录（此文件为手动导出的脱敏环境诊断信息）",
            )
        });
    fs::create_dir_all(target_dir).map_err(|e| format!("无法创建导出目录：{e}"))?;
    let dest = target_dir.join("teleaf-crash-report.txt");
    write_private_file(&dest, raw.as_bytes()).map_err(|e| format!("无法写入崩溃报告：{e}"))?;
    Ok(dest)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let (core, pre) = match trimmed.split_once('-') {
        Some((c, p)) => (c, Some(p.to_owned())),
        None => (trimmed, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

/// Returns true iff `latest` is strictly newer than `current` according to SemVer.
/// Stable releases are considered newer than pre-releases of the same `major.minor.patch`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let (Some(cur), Some(lat)) = (parse_semver(current), parse_semver(latest)) else {
        return false;
    };
    let cur_tuple = (cur.major, cur.minor, cur.patch);
    let lat_tuple = (lat.major, lat.minor, lat.patch);
    if lat_tuple != cur_tuple {
        return lat_tuple > cur_tuple;
    }
    match (cur.pre, lat.pre) {
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (Some(c), Some(l)) => l > c,
        (None, None) => false,
    }
}

/// Parses a GitHub Releases API JSON response (`tag_name`, `html_url`) and computes `UpdateStatus`.
pub fn evaluate_release_json(current: &str, body: &str) -> UpdateStatus {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return UpdateStatus::Error("发布元数据格式无效".into());
    };
    let Some(tag) = val["tag_name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return UpdateStatus::Error("未读取到最新版本号".into());
    };
    let latest = tag.trim_start_matches('v').trim_start_matches('V');
    let url = val["html_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/"))
        .unwrap_or(RELEASES_PAGE_URL)
        .to_owned();
    if is_newer_version(current, latest) {
        UpdateStatus::Available {
            version: latest.to_owned(),
            url,
        }
    } else {
        UpdateStatus::UpToDate {
            current: current.trim_start_matches('v').to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_redacts_home_paths_phones_and_tokens() {
        let raw = "panic at /Users/alice/Documents/teleaf/src/main.rs:42 token=abcdef1234567890abcdef1234567890 phone +8613800138000 hash 0123456789abcdef0123456789abcdef";
        let clean = sanitize_crash_text(raw);
        assert!(!clean.contains("alice"));
        assert!(!clean.contains("abcdef1234567890abcdef1234567890"));
        assert!(!clean.contains("13800138000"));
        assert!(!clean.contains("0123456789abcdef0123456789abcdef"));
        assert!(clean.contains("<HOME_DIR>"));
        assert!(clean.contains("<REDACTED>"));
    }

    #[test]
    fn semver_comparison_handles_prerelease_and_stable_upgrades() {
        assert!(is_newer_version("0.5.0-rc.3", "0.5.0"));
        assert!(is_newer_version("0.5.0-rc.3", "1.0.0"));
        assert!(is_newer_version("1.0.0", "1.0.1"));
        assert!(!is_newer_version("1.0.0", "1.0.0"));
        assert!(!is_newer_version("1.0.0", "1.0.0-rc.1"));
        assert!(!is_newer_version("1.0.0", "0.9.9"));
    }

    #[test]
    fn evaluate_release_json_and_export_crash_report_work() {
        let up = evaluate_release_json(
            "0.5.0-rc.3",
            r#"{"tag_name":"v1.0.0","html_url":"https://github.com/YoisakiKnd/teleaf/releases/tag/v1.0.0"}"#,
        );
        assert_eq!(
            up,
            UpdateStatus::Available {
                version: "1.0.0".into(),
                url: "https://github.com/YoisakiKnd/teleaf/releases/tag/v1.0.0".into(),
            }
        );

        let mut nonce = [0u8; 8];
        getrandom::getrandom(&mut nonce).unwrap();
        let root =
            std::env::temp_dir().join(format!("teleaf-diag-{:016x}", u64::from_ne_bytes(nonce)));
        let data = root.join("data");
        let export = root.join("export");
        fs::create_dir_all(&data).unwrap();
        fs::write(
            data.join(CRASH_FILE_NAME),
            format_crash_report(
                "1.0.0",
                Some("/Users/secretuser/src/a.rs:10"),
                "boom +8613912345678",
            ),
        )
        .unwrap();
        let out = export_crash_report(Some(&data), &export, "1.0.0").unwrap();
        let text = fs::read_to_string(out).unwrap();
        let _ = fs::remove_dir_all(&root);
        assert!(!text.contains("secretuser"));
        assert!(!text.contains("13912345678"));
        assert!(text.contains("Teleaf Redacted Crash Report"));
    }
}
