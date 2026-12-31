use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use directories::ProjectDirs;
use serde_json::{Value, json};

pub const MISSING_DATABASE_KEY: &str = "旧登录数据缺少本地密钥";

pub struct Config {
    api_id: i32,
    api_hash: String,
    database_key: String,
    data_dir: PathBuf,
    session: Option<String>,
}

impl Config {
    pub fn data_dir() -> Result<PathBuf, String> {
        Ok(match env::var_os("TG_DATA_DIR").filter(|p| !p.is_empty()) {
            Some(path) => PathBuf::from(path),
            // Preserve existing sessions when upgrading from the tg-tui name.
            None => ProjectDirs::from("org", "tg-tui", "tg-tui")
                .ok_or("无法确定用户数据目录；请设置 TG_DATA_DIR")?
                .data_local_dir()
                .to_path_buf(),
        })
    }

    pub fn load() -> Result<Option<Self>, String> {
        Self::load_from(Self::data_dir()?)
    }

    /// Load credentials and session data from a host-provided account directory.
    pub fn load_from(data_dir: PathBuf) -> Result<Option<Self>, String> {
        let saved = read_settings(&data_dir)?;
        let (api_id, api_hash) = credentials(&saved);
        let (Some(api_id), Some(api_hash)) = (api_id, api_hash) else {
            return Ok(None);
        };
        let config = Self::with_credentials(
            &data_dir,
            &api_id,
            &api_hash,
            &saved,
            env::var("TG_DB_KEY").ok(),
        )?;
        if saved["database_key"].as_str() != Some(&config.database_key)
            || saved["api_id"] != config.api_id
            || saved["api_hash"].as_str() != Some(&config.api_hash)
        {
            config.save()?;
        }
        Ok(Some(config))
    }

    pub fn save_credentials(api_id: &str, api_hash: &str) -> Result<Self, String> {
        Self::save_credentials_at(Self::data_dir()?, api_id, api_hash)
    }

    /// Save credentials in the same account directory used by `load_from`.
    pub fn save_credentials_at(
        data_dir: PathBuf,
        api_id: &str,
        api_hash: &str,
    ) -> Result<Self, String> {
        let path = data_dir.join("config.json");
        let (saved, corrupt) = match read_object(&path) {
            Ok(saved) => (saved, false),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => (json!({}), true),
            Err(e) => return Err(format!("无法读取配置 {}：{e}", path.display())),
        };
        let config = Self::with_credentials(
            &data_dir,
            api_id,
            api_hash,
            &saved,
            env::var("TG_DB_KEY").ok(),
        )?;
        if corrupt {
            let backup = path.with_extension("json.corrupt");
            if backup.try_exists().map_err(|e| e.to_string())? {
                return Err(format!("备份已存在：{}", backup.display()));
            }
            fs::rename(&path, &backup).map_err(|e| format!("无法备份 {}：{e}", path.display()))?;
        }
        config.save()?;
        Ok(config)
    }

    pub fn saved_credentials() -> (String, String) {
        Self::saved_credentials_at(Self::data_dir().as_deref().ok())
    }

    pub(crate) fn saved_credentials_at(dir: Option<&Path>) -> (String, String) {
        let saved = dir
            .and_then(|path| read_settings(path).ok())
            .unwrap_or_else(|| json!({}));
        let (id, hash) = credentials(&saved);
        (id.unwrap_or_default(), hash.unwrap_or_default())
    }

    pub fn save_recovery(
        api_id: &str,
        api_hash: &str,
        key: &str,
        fresh: bool,
    ) -> Result<Self, String> {
        Self::recover_at(&Self::data_dir()?, api_id, api_hash, key, fresh)
    }

    pub(crate) fn recover_at(
        data_dir: &Path,
        api_id: &str,
        api_hash: &str,
        key: &str,
        fresh: bool,
    ) -> Result<Self, String> {
        let mut saved = read_settings(data_dir)?;
        if fresh {
            let mut random = [0u8; 16];
            getrandom::getrandom(&mut random)
                .map_err(|error| format!("无法创建新登录：{error}"))?;
            let session: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
            saved["session"] = json!(session);
            saved
                .as_object_mut()
                .ok_or("保存的配置格式不正确")?
                .remove("database_key");
        } else {
            if key.is_empty() {
                return Err("请填写旧版本使用的本地密钥；不知道密钥可选择重新登录".into());
            }
            saved["database_key"] = json!(key);
        }
        let config = Self::with_credentials(data_dir, api_id, api_hash, &saved, None)?;
        // A new session leaves the old database and downloads in place. Preserve
        // the previous config too, so its key and session path remain recoverable.
        if fresh {
            let directory = config.session_directory();
            create_private_dir(&directory)?;
            match fs::read(data_dir.join("config.json")) {
                Ok(bytes) => {
                    let path = directory.join("previous-config.json");
                    let mut options = fs::OpenOptions::new();
                    options.write(true).create_new(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        options.mode(0o600);
                    }
                    let mut file = options
                        .open(path)
                        .map_err(|error| format!("无法保留旧配置：{error}"))?;
                    file.write_all(&bytes)
                        .and_then(|_| file.sync_all())
                        .map_err(|error| format!("无法保留旧配置：{error}"))?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("无法保留旧配置：{error}")),
            }
        }
        config.save()?;
        Ok(config)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture() -> Self {
        Self {
            api_id: 123,
            api_hash: "a".repeat(32),
            database_key: "key".into(),
            data_dir: PathBuf::new(),
            session: None,
        }
    }
    fn with_credentials(
        data_dir: &Path,
        api_id: &str,
        api_hash: &str,
        saved: &Value,
        environment_key: Option<String>,
    ) -> Result<Self, String> {
        let api_id = api_id
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|id| *id > 0)
            .ok_or("API ID 应为大于零的数字")?;
        let api_hash = api_hash.trim();
        if api_hash.len() != 32 || !api_hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("API Hash 应为官网提供的 32 位字符，请完整粘贴".into());
        }
        let session = match saved.get("session").and_then(Value::as_str) {
            Some(value)
                if value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                Some(value.to_owned())
            }
            Some(_) => return Err("保存的登录目录格式不正确".into()),
            None => None,
        };
        let directory = session.as_ref().map_or_else(
            || data_dir.to_path_buf(),
            |session| data_dir.join("sessions").join(session),
        );
        let database_key = match saved
            .get("database_key")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|key| !key.is_empty())
            .or_else(|| environment_key.filter(|key| !key.is_empty()))
        {
            Some(key) => key,
            None => {
                match fs::read_dir(directory.join("tdlib")) {
                    Ok(entries) => {
                        for entry in entries {
                            let entry =
                                entry.map_err(|error| format!("无法检查账号数据库：{error}"))?;
                            if entry.file_name() != ".DS_Store" {
                                return Err(MISSING_DATABASE_KEY.into());
                            }
                        }
                    }
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(format!("无法检查账号数据库：{error}"));
                    }
                    _ => {}
                }
                let mut random = [0u8; 32];
                getrandom::getrandom(&mut random)
                    .map_err(|error| format!("无法生成本地密钥：{error}"))?;
                STANDARD.encode(random)
            }
        };
        Ok(Self {
            api_id,
            api_hash: api_hash.into(),
            database_key,
            data_dir: data_dir.into(),
            session,
        })
    }

    fn save(&self) -> Result<(), String> {
        let mut payload = read_settings(&self.data_dir)?;
        payload["api_id"] = json!(self.api_id);
        payload["api_hash"] = json!(self.api_hash);
        payload["database_key"] = json!(self.database_key);
        payload["session"] = json!(self.session);
        write_settings(&self.data_dir, &payload)
    }

    pub fn api_id(&self) -> i32 {
        self.api_id
    }
    pub fn api_hash(&self) -> &str {
        &self.api_hash
    }
    pub fn directory(&self) -> &Path {
        &self.data_dir
    }

    fn session_directory(&self) -> PathBuf {
        self.session.as_ref().map_or_else(
            || self.data_dir.clone(),
            |session| self.data_dir.join("sessions").join(session),
        )
    }

    /// Separate recovery material from TDLib's database key. Both the
    /// authenticated owner and the login session are part of the context.
    #[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
    pub(crate) fn recovery_storage(&self, owner: i64) -> (PathBuf, ring::aead::LessSafeKey) {
        use ring::{aead, hkdf};
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, b"teleaf/draft-recovery/v1");
        let secret = salt.extract(self.database_key.as_bytes());
        let id = owner.to_le_bytes();
        let info = [
            id.as_slice(),
            self.session.as_deref().unwrap_or_default().as_bytes(),
        ];
        let key = secret
            .expand(&info, &aead::CHACHA20_POLY1305)
            .expect("fixed AEAD key length");
        (
            self.session_directory()
                .join(format!("teleaf-drafts-{owner}.bin")),
            aead::LessSafeKey::new(key.into()),
        )
    }

    // Logout may arrive before getMe, or after a damaged backup failed to
    // authenticate. Purge only Teleaf's files in this TDLib login directory.
    #[cfg(any(feature = "tdlib-dynamic", feature = "tdlib-static"))]
    pub(crate) fn clear_recovery_storage(&self) -> std::io::Result<()> {
        for entry in fs::read_dir(self.session_directory())? {
            let entry = entry?;
            let name = entry.file_name();
            if let Some((owner, "bin" | "tmp")) = name
                .to_str()
                .and_then(|s| s.strip_prefix("teleaf-drafts-"))
                .and_then(|s| s.split_once('.'))
                && owner.parse::<i64>().is_ok_and(|id| id > 0)
            {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    pub fn tdlib_parameters(&self, legacy: bool) -> Result<Value, String> {
        let directory = self.session_directory();
        let database_dir = directory.join("tdlib");
        let files_dir = directory.join("files");
        create_private_dir(&database_dir)?;
        create_private_dir(&files_dir)?;
        let saved_settings = read_settings(&self.data_dir).ok();
        let saved_lang = saved_settings
            .as_ref()
            .and_then(|v| v["language"].as_str().map(str::to_owned))
            .map(|code| crate::i18n::Lang::from_code(&code).code())
            .unwrap_or("zh-CN");
        let saved_secret_chats = saved_settings
            .as_ref()
            .and_then(|v| v["use_secret_chats"].as_bool())
            .unwrap_or(false);
        let mut parameters = json!({
            "use_test_dc": false,
            "database_directory": database_dir,
            "files_directory": files_dir,
            "use_file_database": true,
            "use_chat_info_database": true,
            "use_message_database": true,
            "use_secret_chats": saved_secret_chats,
            "enable_storage_optimizer": true,
            "api_id": self.api_id,
            "api_hash": self.api_hash,
            "system_language_code": saved_lang,
            "device_model": "Teleaf",
            "system_version": env::consts::OS,
            "application_version": env!("CARGO_PKG_VERSION")
        });
        if legacy {
            parameters["@type"] = json!("tdlibParameters");
            parameters["ignore_file_names"] = json!(false);
            Ok(json!({
                "@type": "setTdlibParameters", "parameters": parameters,
                "@extra": "set-tdlib-parameters-legacy"
            }))
        } else {
            parameters["@type"] = json!("setTdlibParameters");
            parameters["database_encryption_key"] =
                json!(STANDARD.encode(self.database_key.as_bytes()));
            parameters["@extra"] = json!("set-tdlib-parameters");
            Ok(parameters)
        }
    }

    pub fn encryption_key_request(&self) -> Value {
        json!({
            "@type": "checkDatabaseEncryptionKey",
            "encryption_key": STANDARD.encode(self.database_key.as_bytes()),
            "@extra": "database-key"
        })
    }
}

fn credentials(saved: &Value) -> (Option<String>, Option<String>) {
    resolve_credentials(
        saved,
        (env::var("TG_API_ID").ok(), env::var("TG_API_HASH").ok()),
        (
            option_env!("TELEAF_APP_API_ID")
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned),
            option_env!("TELEAF_APP_API_HASH")
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned),
        ),
    )
}

fn resolve_credentials(
    saved: &Value,
    runtime: (Option<String>, Option<String>),
    bundled: (Option<String>, Option<String>),
) -> (Option<String>, Option<String>) {
    let id = saved
        .get("api_id")
        .and_then(Value::as_i64)
        .map(|id| id.to_string());
    let hash = saved
        .get("api_hash")
        .and_then(Value::as_str)
        .map(str::to_owned);
    // Keep pairs from one source: a partial override must never silently mix
    // a user's ID with the application's hash, or switch an existing session.
    if saved.get("api_id").is_some() || saved.get("api_hash").is_some() {
        (id, hash)
    } else if runtime.0.is_some() || runtime.1.is_some() {
        runtime
    } else {
        bundled
    }
}

pub fn tdlib_boolean_option(name: &str) -> Value {
    json!({"@type":"setOption","name":name,
        "value":{"@type":"optionValueBoolean","value":true},"@extra":"lightweight-option"})
}

pub fn notification_command() -> Result<Option<Vec<String>>, String> {
    match env::var("TG_NOTIFY_CMD") {
        Ok(raw) if raw.len() > 8192 => Err("TG_NOTIFY_CMD 超过 8 KiB".into()),
        Ok(raw) if raw.trim().is_empty() => Ok(None),
        Ok(raw) if raw.trim_start().starts_with('[') => {
            let value =
                serde_json::from_str(&raw).map_err(|_| "TG_NOTIFY_CMD 应为 JSON 参数列表")?;
            parse_notify_command(&value)
        }
        Ok(raw) => parse_notify_command(&json!([raw])),
        Err(env::VarError::NotPresent) => {
            let saved = Config::data_dir().and_then(|dir| read_settings(&dir));
            saved.map_or(Ok(None), |value| {
                parse_notify_command(&value["notify_command"])
            })
        }
        Err(_) => Err("TG_NOTIFY_CMD 不是有效的 UTF-8".into()),
    }
}

fn parse_notify_command(value: &Value) -> Result<Option<Vec<String>>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let argv = value
        .as_array()
        .filter(|args| (1..=16).contains(&args.len()))
        .ok_or("notify_command 应为包含 1 至 16 项的 JSON 参数列表")?;
    let mut total = 0;
    let argv: Vec<String> = argv
        .iter()
        .map(|arg| {
            let arg = arg
                .as_str()
                .filter(|arg| !arg.contains('\0'))
                .ok_or("通知命令参数无效")?;
            total += arg.len();
            if total > 4096 {
                return Err("通知命令参数超过 4 KiB");
            }
            Ok(arg.to_owned())
        })
        .collect::<Result<_, _>>()?;
    if argv[0].trim().is_empty() {
        return Err("通知命令缺少可执行文件".into());
    }
    #[cfg(windows)]
    if std::path::Path::new(&argv[0])
        .extension()
        .is_some_and(|ext| !ext.eq_ignore_ascii_case("exe"))
    {
        return Err("Windows 通知命令需要 .exe 可执行文件".into());
    }
    Ok(Some(argv))
}

#[derive(Default)]
pub struct Preferences {
    pub theme: Option<String>,
    pub native_theme: Option<String>,
    pub window_pinned: Option<bool>,
    pub sidebar_auto_split: Option<bool>,
    /// Preferred fraction of the workspace in thousandths.
    pub sidebar_share: Option<u16>,
    pub chat_wallpaper: Option<bool>,
    pub message_scale: Option<u8>,
    pub hide_notification_body: Option<bool>,
    pub mouse_enabled: Option<bool>,
    pub notifications_enabled: Option<bool>,
    pub download_dir: Option<String>,
    pub parallel_downloads: Option<u8>,
    pub language: Option<String>,
    pub translate_lang: Option<String>,
    pub passcode_salt: Option<String>,
    pub passcode_hash: Option<String>,
    pub use_secret_chats: Option<bool>,
}
impl Preferences {
    pub fn load() -> Self {
        Config::data_dir()
            .map(|dir| Self::load_at(&dir))
            .unwrap_or_default()
    }
    pub fn load_at(dir: &Path) -> Self {
        let Ok(v) = read_settings(dir) else {
            return Self::default();
        };
        Self {
            theme: v["theme"].as_str().map(str::to_owned),
            native_theme: v["native_theme"].as_str().map(str::to_owned),
            window_pinned: v["window_pinned"].as_bool(),
            sidebar_auto_split: v["sidebar_auto_split"].as_bool(),
            sidebar_share: v["sidebar_share"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .filter(|n| (1..1000).contains(n)),
            chat_wallpaper: v["chat_wallpaper"].as_bool(),
            message_scale: v["message_scale"]
                .as_u64()
                .and_then(|n| u8::try_from(n).ok()),
            hide_notification_body: v["hide_notification_body"].as_bool(),
            mouse_enabled: v["mouse_enabled"].as_bool(),
            notifications_enabled: v["notifications_enabled"].as_bool(),
            parallel_downloads: v["parallel_downloads"]
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| matches!(n, 1 | 3 | 6)),
            download_dir: v["download_dir"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            language: v["language"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            translate_lang: v["translate_lang"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            passcode_salt: v["passcode_salt"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            passcode_hash: v["passcode_hash"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            use_secret_chats: v["use_secret_chats"].as_bool(),
        }
    }
    // Only patch the fields explicitly changed by the user.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let mut v = read_settings(dir)?;
        if let Some(value) = &self.theme {
            v["theme"] = json!(value);
        }
        if let Some(value) = &self.native_theme {
            v["native_theme"] = json!(value);
        }
        if let Some(value) = self.message_scale {
            v["message_scale"] = json!(value);
        }
        if let Some(value) = self.sidebar_share {
            v["sidebar_share"] = json!(value);
        }
        for (name, value) in [
            ("window_pinned", self.window_pinned),
            ("sidebar_auto_split", self.sidebar_auto_split),
            ("chat_wallpaper", self.chat_wallpaper),
            ("hide_notification_body", self.hide_notification_body),
        ] {
            if let Some(value) = value {
                v[name] = json!(value);
            }
        }
        if let Some(value) = self.mouse_enabled {
            v["mouse_enabled"] = json!(value);
        }
        if let Some(value) = self.notifications_enabled {
            v["notifications_enabled"] = json!(value);
        }
        if let Some(value) = &self.download_dir {
            v["download_dir"] = json!(value);
        }
        if let Some(value) = self.parallel_downloads {
            v["parallel_downloads"] = json!(value);
        }
        if let Some(value) = &self.language {
            v["language"] = json!(value);
        }
        if let Some(value) = &self.translate_lang {
            v["translate_lang"] = json!(value);
        }
        if let Some(value) = &self.passcode_salt {
            v["passcode_salt"] = json!(value);
        }
        if let Some(value) = &self.passcode_hash {
            v["passcode_hash"] = json!(value);
        }
        if let Some(value) = self.use_secret_chats {
            v["use_secret_chats"] = json!(value);
        }
        write_settings(dir, &v)
    }
}
const MAX_SETTINGS_BYTES: usize = 64 * 1024;
fn write_settings(dir: &Path, settings: &Value) -> Result<(), String> {
    let bytes = settings.to_string();
    if bytes.len() > MAX_SETTINGS_BYTES {
        return Err("config.json 超过 64 KiB".into());
    }
    create_private_dir(dir)?;
    let path = dir.join("config.json");
    let mut random = [0; 16];
    getrandom::getrandom(&mut random).map_err(|e| e.to_string())?;
    let temporary = dir.join(format!("config-{:032x}.tmp", u128::from_ne_bytes(random)));
    write_private_file(&path, &temporary, bytes.as_bytes())
        .map_err(|e| format!("无法保存配置 {}：{e}", path.display()))
}

pub(crate) fn write_private_file(
    path: &Path,
    temporary: &Path,
    bytes: &[u8],
) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(temporary)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
fn read_settings(data_dir: &Path) -> Result<Value, String> {
    let path = data_dir.join("config.json");
    read_object(&path).map_err(|e| format!("无法读取配置 {}：{e}", path.display()))
}
fn read_object(path: &Path) -> std::io::Result<Value> {
    use std::io::{Error, ErrorKind};
    let file = match fs::File::open(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(json!({})),
        result => result?,
    };
    let mut bytes = Vec::new();
    file.take(MAX_SETTINGS_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_SETTINGS_BYTES {
        return Err(Error::new(ErrorKind::InvalidInput, "超过 64 KiB"));
    }
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| Error::new(ErrorKind::InvalidData, "保存的配置格式不正确"))
}

pub(crate) fn create_private_dir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
            .map_err(|error| format!("无法创建数据目录 {}：{error}", path.display()))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("无法设置数据目录权限 {}：{error}", path.display()))?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(path)
        .map_err(|error| format!("无法创建数据目录 {}：{error}", path.display()))?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn temporary_dir() -> PathBuf {
    let mut nonce = [0_u8; 16];
    getrandom::getrandom(&mut nonce).unwrap();
    std::env::temp_dir().join(format!("teleaf-test-{:032x}", u128::from_ne_bytes(nonce)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_preferences_are_independent_patches() {
        let dir = temporary_dir();
        Preferences {
            theme: Some("terminal".into()),
            window_pinned: Some(false),
            sidebar_auto_split: Some(false),
            sidebar_share: Some(300),
            parallel_downloads: Some(6),
            ..Default::default()
        }
        .save(&dir)
        .unwrap();
        Preferences {
            native_theme: Some("dark".into()),
            chat_wallpaper: Some(false),
            message_scale: Some(120),
            hide_notification_body: Some(true),
            ..Default::default()
        }
        .save(&dir)
        .unwrap();
        let p = Preferences::load_at(&dir);
        assert_eq!(p.theme.as_deref(), Some("terminal"));
        assert_eq!(p.native_theme.as_deref(), Some("dark"));
        assert_eq!(p.window_pinned, Some(false));
        assert_eq!(p.sidebar_auto_split, Some(false));
        assert_eq!(p.sidebar_share, Some(300));
        assert_eq!(p.parallel_downloads, Some(6));
        assert_eq!(p.chat_wallpaper, Some(false));
        assert_eq!(p.message_scale, Some(120));
        assert_eq!(p.hide_notification_body, Some(true));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn resolved_keys_survive_reload_and_preferences_preserve_extensions() {
        for key in [json!(null), json!("")] {
            let dir = temporary_dir();
            write_settings(&dir,&json!({"api_id":1,"api_hash":"a".repeat(32),"database_key":key,"extra":[1],"notify_command":["x"]})).unwrap();
            let cfg = Config::load_from(dir.clone()).unwrap().unwrap();
            Preferences {
                mouse_enabled: Some(false),
                ..Default::default()
            }
            .save(&dir)
            .unwrap();
            let saved = read_settings(&dir).unwrap();
            assert_eq!(saved["database_key"], cfg.database_key);
            assert_eq!(saved["extra"], json!([1]));
            assert_eq!(saved["notify_command"], json!(["x"]));
            assert_eq!(saved["mouse_enabled"], false);
            assert_eq!(
                Config::load_from(dir.clone())
                    .unwrap()
                    .unwrap()
                    .database_key,
                cfg.database_key
            );
            fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]
    fn injected_directory_keeps_credentials_and_tdlib_files_in_the_sandbox() {
        let dir = temporary_dir();
        let hash = "a".repeat(32);
        let saved = Config::save_credentials_at(dir.clone(), "123", &hash).unwrap();
        let loaded = Config::load_from(dir.clone()).unwrap().unwrap();
        assert_eq!(loaded.directory(), dir);
        assert_eq!(loaded.api_id(), 123);
        assert_eq!(loaded.api_hash(), hash);
        assert_eq!(loaded.database_key, saved.database_key);
        let params = loaded.tdlib_parameters(false).unwrap();
        assert_eq!(params["database_directory"], json!(dir.join("tdlib")));
        assert_eq!(params["files_directory"], json!(dir.join("files")));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn malformed_settings_are_backed_up_before_setup() {
        let dir = temporary_dir();
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("config.json"), "{").unwrap();
        assert!(
            read_settings(&dir)
                .unwrap_err()
                .contains(&*dir.join("config.json").to_string_lossy())
        );
        Config::save_credentials_at(dir.clone(), "1", &"a".repeat(32)).unwrap();
        assert_eq!(fs::read(dir.join("config.json.corrupt")).unwrap(), b"{");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn notification_config_parses_argv_and_lightweight_options_are_boolean() {
        assert_eq!(
            parse_notify_command(&json!(["example.exe", "an argument; $HOME"])).unwrap(),
            Some(vec!["example.exe".into(), "an argument; $HOME".into()])
        );
        for bad in [
            json!("echo shell syntax"),
            json!([]),
            json!([""]),
            json!(["a", "x".repeat(4096)]),
        ] {
            assert!(parse_notify_command(&bad).is_err());
        }
        for name in ["disable_top_chats", "use_storage_optimizer"] {
            let request = tdlib_boolean_option(name);
            assert_eq!(request["@type"], "setOption");
            assert_eq!(request["name"], name);
            assert_eq!(
                request["value"],
                json!({"@type":"optionValueBoolean","value":true})
            );
        }
    }

    #[test]
    fn application_credentials_skip_setup_without_mixing_overrides() {
        use super::resolve_credentials;
        let bundled = (Some("123".into()), Some("0".repeat(32)));
        assert_eq!(
            resolve_credentials(&serde_json::json!({}), (None, None), bundled.clone()),
            bundled
        );
        let runtime = (Some("456".into()), Some("1".repeat(32)));
        assert_eq!(
            resolve_credentials(&serde_json::json!({}), runtime.clone(), bundled.clone()),
            runtime
        );
        let saved = serde_json::json!({"api_id":789,"api_hash":"2".repeat(32)});
        assert_eq!(
            resolve_credentials(&saved, runtime.clone(), bundled.clone()),
            (Some("789".into()), Some("2".repeat(32)))
        );
        assert_eq!(
            resolve_credentials(&serde_json::json!({"api_id":789}), runtime, bundled.clone()),
            (Some("789".into()), None)
        );
        assert_eq!(
            resolve_credentials(&serde_json::json!({}), (Some("456".into()), None), bundled),
            (Some("456".into()), None)
        );
    }
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn saved_credentials_keep_key_and_private_permissions() {
        let path = temporary_dir();
        let config = Config::with_credentials(
            &path,
            "123",
            "0123456789abcdef0123456789abcdef",
            &json!({}),
            None,
        )
        .expect("create config");
        assert_eq!(
            STANDARD
                .decode(&config.database_key)
                .expect("random key")
                .len(),
            32
        );
        config.save().expect("save");
        let saved = read_settings(&path).expect("read back");
        let reloaded = Config::with_credentials(
            &path,
            "456",
            "abcdef0123456789abcdef0123456789",
            &saved,
            None,
        )
        .expect("edit config");
        assert_eq!(config.database_key, reloaded.database_key);
        reloaded.save().expect("save edited");
        assert_eq!(read_settings(&path).expect("read edited")["api_id"], 456);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path.join("config.json"))
                    .expect("metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(&path).expect("metadata").permissions().mode() & 0o777,
                0o700
            );
        }
        fs::remove_dir_all(path).expect("cleanup");
    }

    #[test]
    fn existing_database_requires_its_original_key() {
        let path = temporary_dir();
        fs::create_dir_all(path.join("tdlib")).expect("mkdir");
        fs::write(path.join("tdlib/td.binlog"), "existing database").expect("fixture");
        let hash = "0123456789abcdef0123456789abcdef";
        let error = Config::with_credentials(&path, "123", hash, &json!({}), None)
            .err()
            .expect("key missing");
        assert_eq!(error, MISSING_DATABASE_KEY);
        assert_eq!(
            Config::with_credentials(
                &path,
                "123",
                hash,
                &json!({"database_key":""}),
                Some(String::new())
            )
            .err()
            .unwrap(),
            MISSING_DATABASE_KEY
        );
        assert!(!path.join("config.json").exists());
        let config =
            Config::with_credentials(&path, "123", hash, &json!({}), Some("original-key".into()))
                .expect("migrate legacy key");
        config.save().expect("save");
        assert_eq!(
            read_settings(&path).expect("read")["database_key"],
            "original-key"
        );
        fs::remove_dir_all(path).expect("cleanup");
    }

    #[test]
    fn fresh_session_preserves_old_data_and_config_and_survives_reload() {
        let path = temporary_dir();
        fs::create_dir_all(path.join("tdlib")).unwrap();
        fs::create_dir_all(path.join("files")).unwrap();
        fs::write(path.join("tdlib/td.binlog"), b"old encrypted database").unwrap();
        fs::write(path.join("files/local-only"), b"old download").unwrap();
        let previous = json!({"api_id":123,"api_hash":"0123456789abcdef0123456789abcdef","database_key":"previous-key"});
        fs::write(path.join("config.json"), previous.to_string()).unwrap();
        let config =
            Config::recover_at(&path, "123", "0123456789abcdef0123456789abcdef", "", true).unwrap();
        let session = config.session_directory();
        assert_ne!(session, path);
        assert_eq!(read_settings(&session).unwrap(), json!({}));
        assert_eq!(
            fs::read(session.join("previous-config.json")).unwrap(),
            previous.to_string().as_bytes()
        );
        let params = config.tdlib_parameters(false).unwrap();
        assert_eq!(params["database_directory"], json!(session.join("tdlib")));
        assert_eq!(
            fs::read(path.join("tdlib/td.binlog")).unwrap(),
            b"old encrypted database"
        );
        assert_eq!(
            fs::read(path.join("files/local-only")).unwrap(),
            b"old download"
        );
        let saved = read_settings(&path).unwrap();
        let reloaded = Config::with_credentials(
            &path,
            "123",
            "0123456789abcdef0123456789abcdef",
            &saved,
            Some("stale-environment-key".into()),
        )
        .unwrap();
        assert_eq!(config.database_key, reloaded.database_key);
        assert_eq!(reloaded.session_directory(), session);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(session.join("previous-config.json"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn recovery_keeps_exact_key_and_ignores_macos_folder_metadata() {
        let path = temporary_dir();
        fs::create_dir_all(path.join("tdlib")).unwrap();
        fs::write(path.join("tdlib/.DS_Store"), b"metadata").unwrap();
        let hash = "0123456789abcdef0123456789abcdef";
        assert!(Config::with_credentials(&path, "123", hash, &json!({}), None).is_ok());
        fs::write(path.join("tdlib/td.binlog"), b"database").unwrap();
        assert!(Config::recover_at(&path, "123", hash, "", false).is_err());
        assert!(!path.join("config.json").exists());
        assert!(Config::recover_at(&path, "bad-id", hash, "", true).is_err());
        assert!(!path.join("sessions").exists());
        let config = Config::recover_at(&path, "123", hash, " original key ", false).unwrap();
        assert_eq!(config.database_key, " original key ");
        assert_eq!(config.session_directory(), path);
        assert_eq!(fs::read(path.join("tdlib/td.binlog")).unwrap(), b"database");
        assert_eq!(
            read_settings(&path).unwrap()["database_key"],
            " original key "
        );
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn tdlib_parameter_formats_keep_the_same_credentials() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let data_dir =
            std::env::temp_dir().join(format!("tg-tui-config-{}-{nonce}", std::process::id()));
        let config = Config {
            api_id: 123,
            api_hash: "test-hash".into(),
            database_key: "secret".into(),
            data_dir: data_dir.clone(),
            session: None,
        };
        let modern = config.tdlib_parameters(false).expect("modern parameters");
        let legacy = config.tdlib_parameters(true).expect("legacy parameters");
        assert_eq!(modern["api_id"], 123);
        for parameters in [&modern, &legacy["parameters"]] {
            assert_eq!(parameters["use_secret_chats"], false);
            assert_eq!(parameters["enable_storage_optimizer"], true);
        }
        assert_eq!(legacy["parameters"]["api_id"], 123);
        assert_eq!(legacy["parameters"]["@type"], "tdlibParameters");
        assert_eq!(modern["database_encryption_key"], STANDARD.encode("secret"));
        assert_eq!(
            config.encryption_key_request()["encryption_key"],
            STANDARD.encode("secret")
        );
        let _ = fs::remove_dir_all(data_dir);
    }
}
