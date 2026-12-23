//! Exclusive ownership of a TDLib account directory for the whole session.
use std::fs::{File, TryLockError};
use std::path::Path;

#[derive(Debug)]
#[must_use = "keep the lock alive until the TDLib worker has shut down"]
pub struct SessionLock(File);

impl SessionLock {
    pub fn acquire(data_dir: &Path) -> Result<Self, String> {
        if !data_dir.is_dir() {
            crate::config::create_private_dir(data_dir)?;
        }
        let path = data_dir.join("teleaf.lock");
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|error| format!("无法打开账号锁 {}：{error}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => Err(format!(
                "已有另一个 Teleaf 实例正在使用此账号目录 {}（可设置 TG_DATA_DIR 使用独立目录）",
                data_dir.display()
            )),
            Err(TryLockError::Error(error)) => {
                Err(format!("无法锁定账号目录 {}：{error}", data_dir.display()))
            }
        }
    }
}

impl Drop for SessionLock {
    fn drop(&mut self) {
        // Never unlink: a concurrent opener may already hold a handle to this inode.
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_until_drop_and_independent_per_directory() {
        let dir = crate::config::temporary_dir();
        let lock = SessionLock::acquire(&dir).unwrap();
        assert!(dir.join("teleaf.lock").is_file());
        let error = SessionLock::acquire(&dir).unwrap_err();
        assert!(error.contains("Teleaf") && error.contains("TG_DATA_DIR"));
        drop(SessionLock::acquire(&dir.join("other")).unwrap());
        drop(lock);
        drop(SessionLock::acquire(&dir).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
