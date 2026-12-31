//! Dedicated Windows Toast notification identity, Start Menu `.lnk` property
//! stamping, and idle-exiting MTA WinRT worker compatible with NSH's COM
//! `INotificationActivationCallback` click-to-open-chat pipeline.
//!
//! Pure XML/tag/Scoop-path helpers compile on all platforms for fast unit tests.
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "com.yoisakiknd.teleaf";
pub const DISPLAY_NAME: &str = "Teleaf";
pub const GROUP: &str = "nsh";
pub const ACTIVATED_ARG: &str = "-ToastActivated";

/// Lowercase hex encoding matching `nsh-platform-windows`'s `launch` decoder.
pub fn hex_encode(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

/// Pure ASCII alphanumeric toast tag (`<= 16` UTF-16 units on every Windows 10/11 build).
pub fn toast_tag(group: i64) -> String {
    if (0..=999_999_999_999).contains(&group) {
        format!("g{group}")
    } else {
        format!("x{:015x}", (group as u64) & 0x0fff_ffff_ffff_ffff)
    }
}

/// Escape XML text while stripping illegal XML 1.0 control characters.
pub fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(ch),
            c if c < ' ' || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {}
            c => out.push(c),
        }
    }
    out
}

/// Build WinRT `<toast>` XML carrying hex-encoded `launch_id` (`"{group}:{chat}"`).
pub fn toast_xml(launch_id: &str, title: &str, body: &str, silent: bool) -> String {
    let mut lines = format!("<text>{}</text>", escape_xml(title));
    if !body.is_empty() {
        lines.push_str(&format!("<text>{}</text>", escape_xml(body)));
    }
    let audio = if silent {
        "<audio silent=\"true\"/>"
    } else {
        ""
    };
    format!(
        "<toast launch=\"{}\"><visual><binding template=\"ToastGeneric\">{lines}</binding></visual>{audio}</toast>",
        hex_encode(launch_id)
    )
}

/// If `exe` sits inside a versioned Scoop directory (`.../scoop/apps/teleaf/<ver>/teleaf.exe`),
/// rewrite it to Scoop's stable `current` junction (`.../scoop/apps/teleaf/current/teleaf.exe`)
/// so `LocalServer32` and Start Menu shortcuts survive `scoop update teleaf`.
pub fn rewrite_scoop_exe_candidate(exe: &Path) -> Option<PathBuf> {
    let file_name = exe.file_name()?;
    let ver_dir = exe.parent()?;
    if ver_dir
        .file_name()?
        .to_str()?
        .eq_ignore_ascii_case("current")
    {
        return None;
    }
    let app_dir = ver_dir.parent()?;
    if !app_dir
        .file_name()?
        .to_str()?
        .eq_ignore_ascii_case("teleaf")
    {
        return None;
    }
    let apps_dir = app_dir.parent()?;
    if !apps_dir.file_name()?.to_str()?.eq_ignore_ascii_case("apps") {
        return None;
    }
    Some(app_dir.join("current").join(file_name))
}

pub fn stable_scoop_exe(exe: &Path) -> PathBuf {
    rewrite_scoop_exe_candidate(exe)
        .filter(|candidate| candidate.is_file())
        .unwrap_or_else(|| exe.to_path_buf())
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use nsh_core::notifications::windows_registry;
    use std::collections::VecDeque;
    use std::sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Duration;
    use teleaf_core::{NotifyCommand, WakeHandle, notifications::enqueue};

    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{
        IToastNotificationFactory, IToastNotificationManagerStatics,
        IToastNotificationManagerStatics2, NotificationSetting, ToastNotification,
        ToastNotificationHistory, ToastNotificationManager, ToastNotifier,
    };
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::{
        InitPropVariantFromCLSID, PROPVARIANT, PVCHF_DEFAULT, PropVariantChangeType,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READWRITE,
    };
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
    };
    use windows::Win32::System::Variant::{VT_CLSID, VT_LPWSTR};
    use windows::Win32::System::WinRT::{
        IActivationFactory, RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED, RO_INIT_TYPE,
        RoInitialize, RoUninitialize,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{
        FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
    };
    use windows::core::{GUID, HSTRING, Interface, PCWSTR};

    const EMBEDDED_ICON: &[u8] = include_bytes!("../icons/teleaf.ico");

    const APP_ID_KEY: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    const ACTIVATOR_KEY: PROPERTYKEY = PROPERTYKEY {
        fmtid: APP_ID_KEY.fmtid,
        pid: 26,
    };

    pub(super) struct Apartment;
    impl Apartment {
        pub(super) fn mta() -> windows::core::Result<Self> {
            Self::initialize(RO_INIT_MULTITHREADED)
        }

        pub(super) fn shell() -> windows::core::Result<Self> {
            Self::initialize(RO_INIT_SINGLETHREADED)
        }

        fn initialize(kind: RO_INIT_TYPE) -> windows::core::Result<Self> {
            // SAFETY: Dedicated worker thread balanced by Drop::drop after COM objects release.
            unsafe {
                RoInitialize(kind)?;
            }
            Ok(Self)
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: Balances this thread's successful RoInitialize.
            unsafe {
                RoUninitialize();
            }
        }
    }

    // Own activation factories per apartment instead of windows-rs process-global
    // statics so RoUninitialize on an idle worker exit never invalidates cached pointers.
    pub(super) struct Factories {
        document: IActivationFactory,
        toast: IToastNotificationFactory,
        manager: IToastNotificationManagerStatics,
        history: IToastNotificationManagerStatics2,
    }

    impl Factories {
        pub(super) fn new() -> windows::core::Result<Self> {
            Ok(Self {
                document: windows::core::factory::<XmlDocument, IActivationFactory>()?,
                toast: windows::core::factory::<ToastNotification, IToastNotificationFactory>()?,
                manager: windows::core::factory::<
                    ToastNotificationManager,
                    IToastNotificationManagerStatics,
                >()?,
                history: windows::core::factory::<
                    ToastNotificationManager,
                    IToastNotificationManagerStatics2,
                >()?,
            })
        }

        pub(super) fn document(&self) -> windows::core::Result<XmlDocument> {
            // SAFETY: Owned factory belongs to the initialized current apartment.
            unsafe { self.document.ActivateInstance()?.cast() }
        }

        pub(super) fn notifier(&self, app_id: &HSTRING) -> windows::core::Result<ToastNotifier> {
            // SAFETY: Typed factory vtable, live HSTRING input and writable ABI output.
            unsafe {
                let mut result = std::ptr::null_mut();
                (self.manager.vtable().CreateToastNotifierWithId)(
                    self.manager.as_raw(),
                    std::mem::transmute_copy(app_id),
                    &mut result,
                )
                .and_then(|| windows::core::Type::from_abi(result))
            }
        }

        pub(super) fn toast(
            &self,
            document: &XmlDocument,
        ) -> windows::core::Result<ToastNotification> {
            // SAFETY: Typed factory and live XML document with writable ABI output.
            unsafe {
                let mut result = std::ptr::null_mut();
                (self.toast.vtable().CreateToastNotification)(
                    self.toast.as_raw(),
                    document.as_raw(),
                    &mut result,
                )
                .and_then(|| windows::core::Type::from_abi(result))
            }
        }

        pub(super) fn history(&self) -> windows::core::Result<ToastNotificationHistory> {
            // SAFETY: Typed factory with writable ABI output.
            unsafe {
                let mut result = std::ptr::null_mut();
                (self.history.vtable().History)(self.history.as_raw(), &mut result)
                    .and_then(|| windows::core::Type::from_abi(result))
            }
        }
    }

    pub(super) fn wide(path: &Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    /// Idempotently materialize `teleaf.ico` inside `<data_dir>/teleaf.ico` so
    /// `AppOptions::icon`, registry `IconUri`, and Start Menu `.lnk` shortcuts
    /// always point to a permanent valid `.ico` file without adding loose files
    /// to the portable `.zip` root.
    pub fn ensure_app_icon(data_dir: Option<&Path>) -> Option<PathBuf> {
        let dir = match data_dir {
            Some(d) => d.to_path_buf(),
            None => teleaf_core::config::Config::data_dir().ok()?,
        };
        let icon_path = dir.join("teleaf.ico");
        let up_to_date = std::fs::metadata(&icon_path)
            .is_ok_and(|meta| meta.is_file() && meta.len() == EMBEDDED_ICON.len() as u64);
        if !up_to_date {
            std::fs::create_dir_all(&dir).ok()?;
            std::fs::write(&icon_path, EMBEDDED_ICON).ok()?;
        }
        Some(std::path::absolute(&icon_path).unwrap_or(icon_path))
    }

    pub(super) fn set_reg_sz(key: &str, name: Option<&str>, value: &str) -> Result<(), String> {
        let key_h = HSTRING::from(key);
        let name_h = name.map(HSTRING::from);
        let data: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        // SAFETY: Valid NUL-terminated UTF-16 key, name and value buffers.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key_h,
                name_h
                    .as_ref()
                    .map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        }
        .ok()
        .map_err(|e| format!("写入 Windows 通知注册表项失败（{key}）：{e}"))
    }

    fn delete_reg_value(key: &str, name: &str) {
        let key_h = HSTRING::from(key);
        let name_h = HSTRING::from(name);
        // SAFETY: Valid HSTRING key and value names under HKCU.
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key_h, &name_h);
        }
    }

    /// Write per-user AUMID and COM `LocalServer32` toast activator keys.
    /// Never writes an empty `IconUri = ""` — if no icon path is available, deletes
    /// any stale empty `IconUri` left by an earlier build.
    pub fn register_registry_identity(
        app_id: &str,
        display_name: &str,
        exe: &Path,
        icon: Option<&Path>,
    ) -> Result<(), String> {
        let aumid_key = windows_registry::app_key(app_id);
        let clsid_str = windows_registry::class_key(app_id);
        set_reg_sz(&aumid_key, Some("DisplayName"), display_name)?;
        set_reg_sz(&aumid_key, Some("CustomActivator"), &clsid_str)?;
        match icon
            .map(|p| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
            .and_then(|p| p.into_os_string().into_string().ok())
            .filter(|s| !s.is_empty())
        {
            Some(icon_uri) => set_reg_sz(&aumid_key, Some("IconUri"), &icon_uri)?,
            None => delete_reg_value(&aumid_key, "IconUri"),
        }
        let stable_exe = stable_scoop_exe(exe);
        let server_key = format!(
            "{}\\LocalServer32",
            windows_registry::class_registry_key(app_id)
        );
        let launch_cmd = format!("\"{}\" {ACTIVATED_ARG}", stable_exe.display());
        set_reg_sz(&server_key, None, &launch_cmd)
    }

    fn apply_shortcut_properties(
        properties: &IPropertyStore,
        app_id: &str,
        clsid: &GUID,
    ) -> windows::core::Result<()> {
        // SAFETY: Valid COM IPropertyStore in the current STA; PROPVARIANT cleans up on drop.
        unsafe {
            let mut value = PROPVARIANT::default();
            PropVariantChangeType(
                &mut value,
                &PROPVARIANT::from(app_id),
                PVCHF_DEFAULT,
                VT_LPWSTR,
            )?;
            properties.SetValue(&APP_ID_KEY, &value)?;
            let activator = InitPropVariantFromCLSID(clsid)?;
            properties.SetValue(&ACTIVATOR_KEY, &activator)?;
            properties.Commit()
        }
    }

    /// Load an existing `.lnk` in place (preserving its target path, arguments,
    /// working directory, and icon) and stamp `System.AppUserModel.ID` +
    /// `System.AppUserModel.ToastActivatorCLSID` only if missing or outdated.
    pub(super) fn stamp_existing_shortcut(
        path: &Path,
        app_id: &str,
        clsid: &GUID,
    ) -> windows::core::Result<bool> {
        let wide_path = wide(path);
        // SAFETY: STA COM is initialized on this thread; wide_path lives through Load/Save.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file: IPersistFile = link.cast()?;
            file.Load(PCWSTR(wide_path.as_ptr()), STGM_READWRITE)?;
            let properties: IPropertyStore = link.cast()?;

            let id_matches = properties.GetValue(&APP_ID_KEY).is_ok_and(|val| {
                val.Anonymous.Anonymous.vt == VT_LPWSTR && {
                    let ptr = val.Anonymous.Anonymous.Anonymous.pwszVal;
                    !ptr.is_null() && ptr.to_string().is_ok_and(|s| s == app_id)
                }
            });
            let clsid_matches = properties.GetValue(&ACTIVATOR_KEY).is_ok_and(|val| {
                val.Anonymous.Anonymous.vt == VT_CLSID && {
                    let ptr = val.Anonymous.Anonymous.Anonymous.puuid;
                    !ptr.is_null() && *ptr == *clsid
                }
            });
            if id_matches && clsid_matches {
                return Ok(false);
            }

            apply_shortcut_properties(&properties, app_id, clsid)?;
            file.Save(PCWSTR(wide_path.as_ptr()), true)?;
        }
        Ok(true)
    }

    pub(super) fn create_shortcut(
        path: &Path,
        executable: &Path,
        icon: Option<&Path>,
        app_id: &str,
        clsid: &GUID,
    ) -> windows::core::Result<()> {
        let wide_exe = wide(executable);
        let wide_path = wide(path);
        // SAFETY: STA COM is initialized on this thread; all UTF-16 buffers outlive each call.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(PCWSTR(wide_exe.as_ptr()))?;
            if let Some(parent) = executable.parent() {
                let wide_dir = wide(parent);
                let _ = link.SetWorkingDirectory(PCWSTR(wide_dir.as_ptr()));
            }
            link.SetDescription(windows::core::w!("Teleaf — Native Telegram Desktop Client"))?;
            if let Some(icon_path) = icon {
                let wide_icon = wide(icon_path);
                let _ = link.SetIconLocation(PCWSTR(wide_icon.as_ptr()), 0);
            }
            let properties: IPropertyStore = link.cast()?;
            apply_shortcut_properties(&properties, app_id, clsid)?;
            let file: IPersistFile = link.cast()?;
            file.Save(PCWSTR(wide_path.as_ptr()), true)?;
        }
        Ok(())
    }

    /// Stamp Scoop's `Scoop Apps\Teleaf.lnk` in place when present (avoiding
    /// split-brain AUMID indexing and duplicate Start Menu entries), or create/stamp
    /// `Teleaf.lnk` for standalone `.zip` users. Must be called inside an STA apartment.
    pub fn sync_shortcuts_in_dir(
        programs_dir: &Path,
        exe: &Path,
        icon: Option<&Path>,
        app_id: &str,
    ) -> Result<bool, String> {
        let clsid = GUID::from_u128(windows_registry::class_id(app_id));
        let scoop_lnk = programs_dir.join("Scoop Apps").join("Teleaf.lnk");
        let root_lnk = programs_dir.join("Teleaf.lnk");
        let stable_exe = stable_scoop_exe(exe);

        if scoop_lnk.is_file() {
            let mut changed = stamp_existing_shortcut(&scoop_lnk, app_id, &clsid)
                .map_err(|e| format!("更新 Scoop 开始菜单快捷方式通知标识失败：{e}"))?;
            if root_lnk.is_file()
                && let Ok(root_changed) = stamp_existing_shortcut(&root_lnk, app_id, &clsid)
            {
                changed |= root_changed;
            }
            return Ok(changed);
        }

        if root_lnk.is_file()
            && let Ok(changed) = stamp_existing_shortcut(&root_lnk, app_id, &clsid)
        {
            return Ok(changed);
        }

        std::fs::create_dir_all(programs_dir)
            .map_err(|e| format!("创建开始菜单程序目录失败：{e}"))?;
        create_shortcut(&root_lnk, &stable_exe, icon, app_id, &clsid)
            .map_err(|e| format!("保存开始菜单通知快捷方式失败：{e}"))?;
        Ok(true)
    }

    fn known_programs_dir() -> Result<PathBuf, String> {
        // SAFETY: SHGetKnownFolderPath allocates CoTaskMem that we immediately copy and free.
        let raw = unsafe {
            let ptr = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None)
                .map_err(|e| format!("读取当前用户开始菜单目录失败：{e}"))?;
            let copied = ptr.to_string();
            CoTaskMemFree(Some(ptr.0.cast()));
            copied.map_err(|e| e.to_string())?
        };
        Ok(PathBuf::from(raw))
    }

    fn sync_user_start_menu_shortcuts(icon: Option<&Path>, app_id: &str) -> Result<bool, String> {
        let _shell =
            Apartment::shell().map_err(|e| format!("初始化 Windows 快捷方式 COM 组件失败：{e}"))?;
        let programs_dir = known_programs_dir()?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        sync_shortcuts_in_dir(&programs_dir, &exe, icon, app_id)
    }

    static STARTUP_REGISTERED: OnceLock<()> = OnceLock::new();

    /// Prepare Windows notification identity before `platform::run_app`:
    /// 1. Materialize `<data_dir>/teleaf.ico` for `AppOptions::icon` & registry `IconUri`.
    /// 2. Synchronously write valid AUMID + `LocalServer32` registry entries.
    /// 3. Spawn a short-lived background STA thread to stamp Start Menu `.lnk` properties
    ///    without delaying first-window paint.
    pub fn prepare_startup(demo: bool) -> Option<PathBuf> {
        if demo {
            return None;
        }
        let icon = ensure_app_icon(None);
        if let Ok(exe) = std::env::current_exe()
            && register_registry_identity(APP_ID, DISPLAY_NAME, &exe, icon.as_deref()).is_ok()
        {
            let _ = STARTUP_REGISTERED.set(());
        }
        let icon_for_lnk = icon.clone();
        let _ = std::thread::Builder::new()
            .name("teleaf-win-lnk".into())
            .spawn(move || {
                let _ = sync_user_start_menu_shortcuts(icon_for_lnk.as_deref(), APP_ID);
            });
        icon
    }

    pub(super) fn known_setting(
        notifier: &ToastNotifier,
    ) -> windows::core::Result<Option<NotificationSetting>> {
        match notifier.Setting() {
            Ok(setting) => Ok(Some(setting)),
            // Unpackaged Win32 apps may not have a settings row until their first Show.
            // Never block the first Show on ERROR_NOT_FOUND (0x80070490).
            Err(error) if error.code().0 as u32 == 0x80070490 => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn setting_name(setting: NotificationSetting) -> &'static str {
        match setting {
            NotificationSetting::Enabled => "已开启",
            NotificationSetting::DisabledForApplication => "应用通知已在系统中关闭",
            NotificationSetting::DisabledForUser => "当前用户的系统通知总开关已关闭",
            NotificationSetting::DisabledByGroupPolicy => "系统组策略禁止通知",
            NotificationSetting::DisabledByManifest => "应用清单禁止通知",
            _ => "系统通知状态受限",
        }
    }

    pub(super) fn check_known_setting(
        notifier: &ToastNotifier,
        display_name: &str,
    ) -> Result<bool, String> {
        let setting =
            known_setting(notifier).map_err(|e| format!("读取 Windows 通知权限状态失败：{e}"))?;
        if let Some(setting) = setting
            && setting != NotificationSetting::Enabled
        {
            return Err(format!(
                "Windows 阻止了 {display_name} 弹出通知（{}）；请在“Windows 设置 -> 系统 -> 通知”中开启 Teleaf 通知",
                setting_name(setting)
            ));
        }
        Ok(setting.is_some())
    }

    pub(super) fn missing_history_is_ok(
        result: windows::core::Result<()>,
    ) -> windows::core::Result<()> {
        match result {
            Err(error) if error.code().0 as u32 == 0x80070490 => Ok(()),
            other => other,
        }
    }

    #[derive(Default)]
    struct Pending {
        commands: VecDeque<NotifyCommand>,
        closed: bool,
    }

    #[derive(Default)]
    struct Queue {
        pending: Mutex<Pending>,
        cond: Condvar,
    }

    struct WorkerSender(Arc<Queue>);
    struct WorkerReceiver(Arc<Queue>);

    fn worker_channel() -> (WorkerSender, WorkerReceiver) {
        let q = Arc::<Queue>::default();
        (WorkerSender(q.clone()), WorkerReceiver(q))
    }

    impl WorkerSender {
        fn send(&self, cmd: NotifyCommand) -> Result<(), NotifyCommand> {
            let mut guard = self.0.pending.lock().unwrap_or_else(|e| e.into_inner());
            if guard.closed {
                return Err(cmd);
            }
            enqueue(&mut guard.commands, cmd, false);
            self.0.cond.notify_one();
            Ok(())
        }
    }

    impl WorkerReceiver {
        fn recv_timeout(&self, timeout: Duration) -> Result<NotifyCommand, ()> {
            let guard = self.0.pending.lock().unwrap_or_else(|e| e.into_inner());
            let (mut guard, _) = self
                .0
                .cond
                .wait_timeout_while(guard, timeout, |q| q.commands.is_empty() && !q.closed)
                .unwrap_or_else(|e| e.into_inner());
            if let Some(cmd) = guard.commands.pop_front() {
                return Ok(cmd);
            }
            guard.closed = true;
            Err(())
        }
    }

    impl Drop for WorkerSender {
        fn drop(&mut self) {
            self.0
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .closed = true;
            self.0.cond.notify_one();
        }
    }

    impl Drop for WorkerReceiver {
        fn drop(&mut self) {
            self.0
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .closed = true;
        }
    }

    /// Bounded, idle-exiting MTA WinRT toast dispatcher.
    /// Zero background threads when idle; exits after 30s without notifications.
    pub struct WinNotifier {
        app_id: String,
        suppress_popup: bool,
        worker: Mutex<Option<WorkerSender>>,
        last_error: Arc<Mutex<Option<String>>>,
        reported_once: Arc<AtomicBool>,
    }

    impl Default for WinNotifier {
        fn default() -> Self {
            Self::new(APP_ID, false)
        }
    }

    impl WinNotifier {
        pub fn new(app_id: impl Into<String>, suppress_popup: bool) -> Self {
            Self {
                app_id: app_id.into(),
                suppress_popup,
                worker: Mutex::new(None),
                last_error: Arc::new(Mutex::new(None)),
                reported_once: Arc::new(AtomicBool::new(false)),
            }
        }

        pub fn take_error(&self) -> Option<String> {
            self.last_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
        }

        pub fn dispatch(&self, command: NotifyCommand, wake: &Arc<dyn WakeHandle>) {
            let mut slot = self.worker.lock().unwrap_or_else(|e| e.into_inner());
            let command = if let Some(sender) = slot.as_ref() {
                match sender.send(command) {
                    Ok(()) => return,
                    Err(returned) => returned,
                }
            } else {
                command
            };

            let (sender, receiver) = worker_channel();
            let _ = sender.send(command);

            let app_id = self.app_id.clone();
            let suppress = self.suppress_popup;
            let err_slot = self.last_error.clone();
            let reported = self.reported_once.clone();
            let thread_wake = wake.clone();

            match std::thread::Builder::new()
                .name("teleaf-win-notify".into())
                .spawn(move || {
                    if let Err(err) = run_worker(receiver, &app_id, suppress, &reported)
                        && !reported.swap(true, Ordering::AcqRel)
                    {
                        *err_slot.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(format!("桌面通知不可用：{err}"));
                        thread_wake.wake();
                    }
                }) {
                Ok(_) => {
                    *slot = Some(sender);
                }
                Err(err) => {
                    if !self.reported_once.swap(true, Ordering::AcqRel) {
                        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(format!("无法启动 Windows 通知线程：{err}"));
                        wake.wake();
                    }
                }
            }
        }
    }

    fn run_worker(
        receiver: WorkerReceiver,
        app_id: &str,
        suppress_popup: bool,
        reported_once: &AtomicBool,
    ) -> Result<(), String> {
        if app_id == APP_ID && STARTUP_REGISTERED.get().is_none() {
            let icon = ensure_app_icon(None);
            if let Ok(exe) = std::env::current_exe() {
                register_registry_identity(APP_ID, DISPLAY_NAME, &exe, icon.as_deref())?;
                let _ = STARTUP_REGISTERED.set(());
            }
        }

        let _apartment =
            Apartment::mta().map_err(|e| format!("初始化 Windows 通知组件失败：{e}"))?;
        {
            let factories =
                Factories::new().map_err(|e| format!("加载 Windows 通知工厂失败：{e}"))?;
            let app_h = HSTRING::from(app_id);
            let group_h = HSTRING::from(GROUP);
            let notifier = factories
                .notifier(&app_h)
                .map_err(|e| format!("创建 Windows 通知发送器失败（{app_id}）：{e}"))?;
            let mut pending_setting = !check_known_setting(&notifier, DISPLAY_NAME)?;

            while let Ok(command) = receiver.recv_timeout(Duration::from_secs(30)) {
                let showing = matches!(&command, NotifyCommand::Show { .. });
                let (stage, result) = match command {
                    NotifyCommand::Show {
                        group,
                        chat,
                        title,
                        body,
                        silent,
                    } => (
                        "发送 Windows 通知",
                        (|| {
                            let launch = format!("{group}:{chat}");
                            let document = factories.document()?;
                            document.LoadXml(&HSTRING::from(toast_xml(
                                &launch, &title, &body, silent,
                            )))?;
                            let toast = factories.toast(&document)?;
                            toast.SetTag(&HSTRING::from(toast_tag(group)))?;
                            toast.SetGroup(&group_h)?;
                            if suppress_popup {
                                toast.SetSuppressPopup(true)?;
                            }
                            notifier.Show(&toast)
                        })(),
                    ),
                    NotifyCommand::Remove { group, .. } => (
                        "撤回 Windows 通知",
                        factories.history().and_then(|history| {
                            missing_history_is_ok(history.RemoveGroupedTagWithId(
                                &HSTRING::from(toast_tag(group)),
                                &group_h,
                                &app_h,
                            ))
                        }),
                    ),
                    NotifyCommand::Clear => (
                        "清理 Windows 通知",
                        factories.history().and_then(|history| {
                            missing_history_is_ok(history.RemoveGroupWithId(&group_h, &app_h))
                        }),
                    ),
                };
                result.map_err(|e| format!("{stage}失败：{e}"))?;
                if showing {
                    if pending_setting {
                        pending_setting = !check_known_setting(&notifier, DISPLAY_NAME)?;
                    }
                    // A successful Show proves notifications are live again; re-arm error banner
                    // if the user later disables notifications.
                    reported_once.store(false, Ordering::Release);
                }
            }
        }
        Ok(())
    }

    /// Synchronously validate & repair icon + registry + Start Menu `.lnk` identity
    /// and send an immediate test toast, returning `"Windows Toast"` or an actionable
    /// Chinese diagnostic string.
    pub fn send_test_notification(data_dir: Option<&Path>) -> Result<&'static str, String> {
        let icon = ensure_app_icon(data_dir);
        let exe = std::env::current_exe().map_err(|e| format!("读取当前程序路径失败：{e}"))?;
        register_registry_identity(APP_ID, DISPLAY_NAME, &exe, icon.as_deref())?;
        let _ = STARTUP_REGISTERED.set(());

        // Stamp Start Menu shortcut on a clean STA thread before entering MTA WinRT.
        let icon_for_lnk = icon.clone();
        let lnk_res = std::thread::Builder::new()
            .name("teleaf-test-lnk".into())
            .spawn(move || sync_user_start_menu_shortcuts(icon_for_lnk.as_deref(), APP_ID))
            .map_err(|e| format!("启动快捷方式校验线程失败：{e}"))?
            .join()
            .map_err(|_| "快捷方式校验线程异常退出".to_owned())?;
        lnk_res?;

        let _apartment =
            Apartment::mta().map_err(|e| format!("初始化 Windows 通知组件失败：{e}"))?;
        {
            let factories =
                Factories::new().map_err(|e| format!("加载 Windows 通知工厂失败：{e}"))?;
            let app_h = HSTRING::from(APP_ID);
            let notifier = factories
                .notifier(&app_h)
                .map_err(|e| format!("创建 Windows 通知发送器失败：{e}"))?;
            let _ = check_known_setting(&notifier, DISPLAY_NAME)?;

            let document = factories
                .document()
                .map_err(|e| format!("创建通知 XML 文档失败：{e}"))?;
            document
                .LoadXml(&HSTRING::from(toast_xml(
                    "0:0",
                    "Teleaf 通知测试",
                    "系统通知已连接。点击通知可直接回到会话。",
                    false,
                )))
                .map_err(|e| format!("加载通知 XML 失败：{e}"))?;
            let toast = factories
                .toast(&document)
                .map_err(|e| format!("创建 Windows 通知对象失败：{e}"))?;
            toast
                .SetTag(&HSTRING::from("teleaf_test"))
                .map_err(|e| format!("设置通知标签失败：{e}"))?;
            toast
                .SetGroup(&HSTRING::from(GROUP))
                .map_err(|e| format!("设置通知分组失败：{e}"))?;
            notifier
                .Show(&toast)
                .map_err(|e| format!("发送 Windows 测试通知失败：{e}"))?;
            let _ = check_known_setting(&notifier, DISPLAY_NAME)?;
        }
        Ok("Windows Toast")
    }
}

#[cfg(target_os = "windows")]
pub use imp::{
    WinNotifier, ensure_app_icon, prepare_startup, register_registry_identity,
    send_test_notification, sync_shortcuts_in_dir,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_xml_tag_and_scoop_path_helpers_are_well_formed() {
        assert_eq!(
            hex_encode("12:-100987654321"),
            "31323a2d313030393837363534333231"
        );
        assert_eq!(toast_tag(0), "g0");
        assert_eq!(toast_tag(42), "g42");
        assert!(toast_tag(-99).len() <= 16);
        assert!(toast_tag(i64::MIN).len() <= 16);
        assert!(toast_tag(i64::MAX).len() <= 16);
        assert!(
            toast_tag(i64::MIN)
                .chars()
                .all(|c| c.is_ascii_alphanumeric())
        );

        let xml = toast_xml(
            "7:-100123",
            "群组 <&> \"标题\"\u{0007}",
            "正文 </text><audio silent='false'/>",
            true,
        );
        assert!(xml.starts_with("<toast launch=\"373a2d313030313233\">"));
        assert!(xml.contains("&lt;&amp;&gt; &quot;标题&quot;"));
        assert!(!xml.contains('\u{0007}'));
        assert!(xml.contains("&lt;/text&gt;&lt;audio silent=&apos;false&apos;/&gt;"));
        assert!(xml.ends_with("<audio silent=\"true\"/></toast>"));

        let versioned = Path::new("/scoop/apps/teleaf/0.5.1/teleaf.exe");
        assert_eq!(
            rewrite_scoop_exe_candidate(versioned),
            Some(PathBuf::from("/scoop/apps/teleaf/current/teleaf.exe"))
        );
        let already_current = Path::new("/scoop/apps/teleaf/current/teleaf.exe");
        assert_eq!(rewrite_scoop_exe_candidate(already_current), None);
        let portable = Path::new("/Downloads/teleaf/teleaf.exe");
        assert_eq!(rewrite_scoop_exe_candidate(portable), None);

        // Verify real filesystem resolution when `current/teleaf.exe` exists vs doesn't.
        let tmp = tempfile::tempdir().unwrap();
        let ver_dir = tmp.path().join("apps").join("teleaf").join("0.5.1");
        let cur_dir = tmp.path().join("apps").join("teleaf").join("current");
        std::fs::create_dir_all(&ver_dir).unwrap();
        let ver_exe = ver_dir.join("teleaf.exe");
        std::fs::write(&ver_exe, b"stub").unwrap();
        assert_eq!(stable_scoop_exe(&ver_exe), ver_exe);
        std::fs::create_dir_all(&cur_dir).unwrap();
        let cur_exe = cur_dir.join("teleaf.exe");
        std::fs::write(&cur_exe, b"stub").unwrap();
        assert_eq!(stable_scoop_exe(&ver_exe), cur_exe);
    }

    #[cfg(target_os = "windows")]
    mod windows_tests {
        use super::super::imp::*;
        use super::super::*;
        use nsh_core::notifications::windows_registry;
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        use teleaf_core::{NotifyCommand, WakeHandle, host::NoopWaker};
        use windows::UI::Notifications::NotificationSetting;
        use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
        };
        use windows::Win32::System::Registry::{
            HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW,
        };
        use windows::Win32::System::Variant::{VT_CLSID, VT_LPWSTR};
        use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{GUID, HSTRING, Interface, PCWSTR};

        fn read_reg_sz(subkey: &str, value_name: Option<&str>) -> Result<String, u32> {
            let subkey_h = HSTRING::from(subkey);
            let name_h = value_name.map(HSTRING::from);
            let mut buffer = [0u16; 512];
            let mut size = std::mem::size_of_val(&buffer) as u32;
            // SAFETY: Valid stack UTF-16 buffer and byte size for HKCU REG_SZ query.
            let err = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &subkey_h,
                    name_h
                        .as_ref()
                        .map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buffer.as_mut_ptr().cast()),
                    Some(&mut size),
                )
            };
            if err.is_err() {
                return Err(err.0);
            }
            Ok(String::from_utf16(&buffer[..size as usize / 2 - 1]).unwrap())
        }

        struct RegCleanup(Vec<String>);
        impl Drop for RegCleanup {
            fn drop(&mut self) {
                for key in &self.0 {
                    let h = HSTRING::from(key);
                    // SAFETY: Deletes only isolated per-test HKCU subkeys generated below.
                    unsafe {
                        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &h);
                        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &h);
                    }
                }
            }
        }

        #[test]
        fn registry_identity_heals_empty_icon_uri_and_delivers_via_win_notifier() {
            let tmp = tempfile::tempdir().unwrap();
            let icon = ensure_app_icon(Some(tmp.path())).expect("teleaf.ico must materialize");
            assert!(icon.is_file());
            assert!(icon.metadata().unwrap().len() > 1024);
            // Second call is idempotent.
            assert_eq!(ensure_app_icon(Some(tmp.path())).as_ref(), Some(&icon));

            let nonce = format!(
                "{}-{:x}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let test_app_id = format!("com.yoisakiknd.teleaf.test.{nonce}");
            let aumid_key = windows_registry::app_key(&test_app_id);
            let clsid_key = windows_registry::class_registry_key(&test_app_id);
            let _cleanup = RegCleanup(vec![aumid_key.clone(), clsid_key.clone()]);

            let exe = std::env::current_exe().unwrap();

            // 1. Pre-seed broken empty IconUri = "" (v0.5.0 regression) and verify healing:
            set_reg_sz(&aumid_key, Some("IconUri"), "").unwrap();
            assert_eq!(read_reg_sz(&aumid_key, Some("IconUri")).unwrap(), "");

            // Without icon, broken empty IconUri must be deleted (never left as "").
            register_registry_identity(&test_app_id, "Teleaf Test", &exe, None).unwrap();
            assert_eq!(
                read_reg_sz(&aumid_key, Some("IconUri")),
                Err(ERROR_FILE_NOT_FOUND.0)
            );

            // With icon, IconUri must hold the valid absolute .ico path.
            register_registry_identity(&test_app_id, "Teleaf Test", &exe, Some(&icon)).unwrap();
            assert_eq!(
                read_reg_sz(&aumid_key, Some("DisplayName")).unwrap(),
                "Teleaf Test"
            );
            assert_eq!(
                read_reg_sz(&aumid_key, Some("CustomActivator")).unwrap(),
                windows_registry::class_key(&test_app_id)
            );
            assert_eq!(
                read_reg_sz(&aumid_key, Some("IconUri")).unwrap(),
                icon.to_str().unwrap()
            );
            let server =
                read_reg_sz(&format!("{clsid_key}\\LocalServer32"), None).expect("LocalServer32");
            assert!(server.ends_with(" -ToastActivated"), "{server}");

            // 2. Verify WinRT Factories + WinNotifier end-to-end on Windows / windows-2022 CI:
            let setting = {
                let _apt = Apartment::mta().unwrap();
                let factories = Factories::new().unwrap();
                let notifier = factories
                    .notifier(&HSTRING::from(&test_app_id))
                    .expect("registered AUMID must create ToastNotifier");
                known_setting(&notifier).expect("missing initial Setting row must not error")
            };

            if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
                && (setting.is_none() || setting == Some(NotificationSetting::Enabled))
            {
                let wake: Arc<dyn WakeHandle> = Arc::new(NoopWaker);
                let notifier = WinNotifier::new(test_app_id.clone(), true);
                notifier.dispatch(
                    NotifyCommand::Show {
                        group: 7,
                        chat: -10042,
                        title: "Teleaf Windows CI".into(),
                        body: "Toast regression verified".into(),
                        silent: true,
                    },
                    &wake,
                );
                notifier.dispatch(
                    NotifyCommand::Remove {
                        group: 7,
                        chat: -10042,
                    },
                    &wake,
                );
                notifier.dispatch(NotifyCommand::Clear, &wake);

                // Give the worker up to 2s to drain Show + Remove + Clear and verify no error occurred.
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    if let Some(err) = notifier.take_error() {
                        panic!("WinNotifier reported unexpected error on CI: {err}");
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                assert_eq!(notifier.take_error(), None);
            }
        }

        #[test]
        fn scoop_and_portable_shortcuts_receive_idempotent_aumid_and_clsid_properties() {
            let _shell = Apartment::shell().unwrap();
            let tmp = tempfile::tempdir().unwrap();
            let icon = ensure_app_icon(Some(tmp.path())).unwrap();
            let exe = std::env::current_exe().unwrap();
            let test_app_id = "com.yoisakiknd.teleaf.lnk-test";
            let expected_clsid = GUID::from_u128(windows_registry::class_id(test_app_id));

            let verify_lnk = |path: &Path| {
                let wide_path = wide(path);
                // SAFETY: STA initialized; reading test .lnk properties.
                unsafe {
                    let link: IShellLinkW =
                        CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                    let file: IPersistFile = link.cast().unwrap();
                    file.Load(PCWSTR(wide_path.as_ptr()), STGM_READ).unwrap();
                    let props: IPropertyStore = link.cast().unwrap();
                    let app_prop = props
                        .GetValue(&windows::Win32::Foundation::PROPERTYKEY {
                            fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
                            pid: 5,
                        })
                        .unwrap();
                    assert_eq!(app_prop.Anonymous.Anonymous.vt, VT_LPWSTR);
                    assert_eq!(
                        app_prop
                            .Anonymous
                            .Anonymous
                            .Anonymous
                            .pwszVal
                            .to_string()
                            .unwrap(),
                        test_app_id
                    );
                    let act_prop = props
                        .GetValue(&windows::Win32::Foundation::PROPERTYKEY {
                            fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
                            pid: 26,
                        })
                        .unwrap();
                    assert_eq!(act_prop.Anonymous.Anonymous.vt, VT_CLSID);
                    assert_eq!(
                        *act_prop.Anonymous.Anonymous.Anonymous.puuid,
                        expected_clsid
                    );
                }
            };

            // Case 1: Scoop install — unstamped `Scoop Apps\Teleaf.lnk` exists.
            let scoop_programs = tmp.path().join("programs_scoop");
            let scoop_dir = scoop_programs.join("Scoop Apps");
            std::fs::create_dir_all(&scoop_dir).unwrap();
            let scoop_lnk = scoop_dir.join("Teleaf.lnk");
            // Create an unstamped shortcut just like Scoop's `shortcuts` manifest does:
            unsafe {
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                link.SetPath(PCWSTR(wide(&exe).as_ptr())).unwrap();
                let file: IPersistFile = link.cast().unwrap();
                file.Save(PCWSTR(wide(&scoop_lnk).as_ptr()), true).unwrap();
            }
            assert!(
                sync_shortcuts_in_dir(&scoop_programs, &exe, Some(&icon), test_app_id).unwrap()
            );
            assert!(
                !scoop_programs.join("Teleaf.lnk").exists(),
                "must stamp Scoop shortcut in place without creating duplicate root Teleaf.lnk"
            );
            verify_lnk(&scoop_lnk);
            // Second run must be an idempotent no-op (returns Ok(false)).
            assert!(
                !sync_shortcuts_in_dir(&scoop_programs, &exe, Some(&icon), test_app_id).unwrap()
            );

            // Case 2: Portable .zip install — no Scoop shortcut exists.
            let portable_programs = tmp.path().join("programs_portable");
            assert!(
                sync_shortcuts_in_dir(&portable_programs, &exe, Some(&icon), test_app_id).unwrap()
            );
            let root_lnk = portable_programs.join("Teleaf.lnk");
            assert!(root_lnk.is_file());
            verify_lnk(&root_lnk);
            assert!(
                !sync_shortcuts_in_dir(&portable_programs, &exe, Some(&icon), test_app_id).unwrap()
            );
        }
    }
}
