//! Bounded multi-account registry (max 4 accounts) using isolated `sessions/<id>` directories.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub const MAX_ACCOUNTS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSlot {
    pub session_id: String, // "" for default root session, or 32-hex session directory name
    pub label: String,
    pub username: String,
    pub user_id: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct AccountsFile {
    accounts: Vec<AccountSlot>,
}

fn accounts_path(dir: &Path) -> PathBuf {
    dir.join("accounts.json")
}

fn read_accounts_file(dir: &Path) -> AccountsFile {
    let Ok(file) = fs::File::open(accounts_path(dir)) else {
        return AccountsFile::default();
    };
    let mut bytes = Vec::new();
    if file.take(32 * 1024).read_to_end(&mut bytes).is_err() {
        return AccountsFile::default();
    }
    let mut parsed: AccountsFile = serde_json::from_slice(&bytes).unwrap_or_default();
    parsed.accounts.truncate(MAX_ACCOUNTS);
    parsed
}

fn write_accounts_file(dir: &Path, data: &AccountsFile) -> Result<(), String> {
    let bytes = serde_json::to_vec(data).map_err(|e| format!("无法序列化账号列表：{e}"))?;
    let mut nonce = [0u8; 8];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("accounts-{:016x}.tmp", u64::from_ne_bytes(nonce)));
    crate::config::create_private_dir(dir)?;
    crate::config::write_private_file(&accounts_path(dir), &tmp, &bytes)
        .map_err(|e| format!("无法保存账号列表：{e}"))
}

fn read_active_session(dir: &Path) -> String {
    let Ok(raw) = fs::read(dir.join("config.json")) else {
        return String::new();
    };
    serde_json::from_slice::<Value>(&raw)
        .ok()
        .and_then(|v| v["session"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn set_active_session(dir: &Path, session_id: &str) -> Result<(), String> {
    let path = dir.join("config.json");
    let mut payload = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if session_id.is_empty() {
        if let Some(obj) = payload.as_object_mut() {
            obj.remove("session");
        }
    } else {
        payload["session"] = json!(session_id);
    }
    // Preserve credentials while switching session directory cleanly.
    let bytes = payload.to_string();
    let mut nonce = [0u8; 8];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("config-sw-{:016x}.tmp", u64::from_ne_bytes(nonce)));
    crate::config::create_private_dir(dir)?;
    crate::config::write_private_file(&path, &tmp, bytes.as_bytes())
        .map_err(|e| format!("无法切换账号配置：{e}"))
}

#[derive(Default)]
pub struct AccountManager {
    pub slots: Vec<AccountSlot>,
    pub active_session: String,
}

impl AccountManager {
    pub fn load(&mut self, dir: &Path) {
        self.active_session = read_active_session(dir);
        let mut file = read_accounts_file(dir);
        if file.accounts.is_empty() {
            file.accounts.push(AccountSlot {
                session_id: self.active_session.clone(),
                label: "主账号".into(),
                username: String::new(),
                user_id: 0,
            });
        } else if !file
            .accounts
            .iter()
            .any(|a| a.session_id == self.active_session)
            && file.accounts.len() < MAX_ACCOUNTS
        {
            file.accounts.push(AccountSlot {
                session_id: self.active_session.clone(),
                label: "当前账号".into(),
                username: String::new(),
                user_id: 0,
            });
        }
        self.slots = file.accounts;
    }

    pub fn sync_current_identity(&mut self, dir: &Path, user_id: i64, label: &str, username: &str) {
        if self.slots.is_empty() {
            self.load(dir);
        }
        let clean_label: String = label.trim().chars().take(64).collect();
        let clean_user: String = username
            .trim()
            .trim_start_matches('@')
            .chars()
            .take(32)
            .collect();
        if let Some(slot) = self
            .slots
            .iter_mut()
            .find(|s| s.session_id == self.active_session)
        {
            slot.user_id = user_id;
            if !clean_label.is_empty() {
                slot.label = clean_label;
            }
            slot.username = clean_user;
        } else if self.slots.len() < MAX_ACCOUNTS {
            self.slots.push(AccountSlot {
                session_id: self.active_session.clone(),
                label: if clean_label.is_empty() {
                    "账号".into()
                } else {
                    clean_label
                },
                username: clean_user,
                user_id,
            });
        }
        let _ = write_accounts_file(
            dir,
            &AccountsFile {
                accounts: self.slots.clone(),
            },
        );
    }

    pub fn add_account(&mut self, dir: &Path, label: &str) -> Result<String, String> {
        if self.slots.is_empty() {
            self.load(dir);
        }
        if self.slots.len() >= MAX_ACCOUNTS {
            return Err(format!("最多同时保存 {MAX_ACCOUNTS} 个账号"));
        }
        let mut random = [0u8; 16];
        getrandom::getrandom(&mut random).map_err(|e| format!("无法生成账号标识：{e}"))?;
        let session_id: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let clean: String = label.trim().chars().take(64).collect();
        let slot_label = if clean.is_empty() {
            format!("账号 {}", self.slots.len() + 1)
        } else {
            clean
        };
        self.slots.push(AccountSlot {
            session_id: session_id.clone(),
            label: slot_label,
            username: String::new(),
            user_id: 0,
        });
        write_accounts_file(
            dir,
            &AccountsFile {
                accounts: self.slots.clone(),
            },
        )?;
        self.switch_to(dir, &session_id)?;
        Ok(session_id)
    }

    pub fn switch_to(&mut self, dir: &Path, session_id: &str) -> Result<bool, String> {
        if self.slots.is_empty() {
            self.load(dir);
        }
        if !self.slots.iter().any(|s| s.session_id == session_id) {
            return Err("未找到目标账号".into());
        }
        if self.active_session == session_id {
            return Ok(false);
        }
        set_active_session(dir, session_id)?;
        self.active_session = session_id.to_owned();
        Ok(true)
    }

    pub fn remove_account(&mut self, dir: &Path, session_id: &str) -> Result<(), String> {
        if self.slots.is_empty() {
            self.load(dir);
        }
        if self.active_session == session_id {
            return Err("请先切换到其他账号后再移除当前账号".into());
        }
        self.slots.retain(|s| s.session_id != session_id);
        write_accounts_file(
            dir,
            &AccountsFile {
                accounts: self.slots.clone(),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_manager_bounds_to_four_and_switches_sessions() {
        let dir = crate::config::temporary_dir();
        let mut mgr = AccountManager::default();
        mgr.load(&dir);
        assert_eq!(mgr.slots.len(), 1);
        let s2 = mgr.add_account(&dir, "工作号").unwrap();
        assert_eq!(mgr.active_session, s2);
        let _s3 = mgr.add_account(&dir, "测试号").unwrap();
        let _s4 = mgr.add_account(&dir, "备用号").unwrap();
        assert!(mgr.add_account(&dir, "超限号").is_err());
        assert_eq!(mgr.slots.len(), MAX_ACCOUNTS);
        assert!(mgr.switch_to(&dir, &s2).unwrap());
        assert_eq!(read_active_session(&dir), s2);
        assert!(mgr.remove_account(&dir, &s2).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
