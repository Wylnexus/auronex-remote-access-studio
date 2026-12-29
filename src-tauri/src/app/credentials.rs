//! 本机加密保存的主机密码（**不使用系统钥匙串**）。
//!
//! 密码仅在用户明确勾选“保存密码”后写入应用数据目录内的本机文件：
//! - `credentials.key`：安装级随机 256 位 AES 密钥（Unix 0600；仅本用户可读）；
//! - `credentials.enc`：AES-256-GCM 加密的 `host_id -> password` JSON（随机
//!   96 位 nonce + 认证标签，关联数据绑定格式版本）。
//!
//! 安全权衡（C26 用户明确确认的“方案 B”）：密钥与密文同目录、由应用自行
//! 管理，只能防止误读/普通备份泄露；不能防御能读取同一系统账户文件的攻击者。
//! 仍绝不写入数据库、日志、事件或 localStorage，也不访问 OS 钥匙串，因此
//! 不会触发 macOS 钥匙串授权弹框。文件缺失/损坏时按“未保存”处理，不回退
//! 明文保存。

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use aes_gcm::aead::array::Array;
use aes_gcm::aead::consts::U12;
use aes_gcm::aead::{Aead, Generate, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use serde::{Deserialize, Serialize};

/// 本机加密密码数据文件名（位于应用数据目录）。
pub const CREDENTIALS_FILE_NAME: &str = "credentials.enc";
/// 本机加密密码密钥文件名（位于应用数据目录）。
pub const CREDENTIALS_KEY_FILE_NAME: &str = "credentials.key";

const CREDENTIALS_VERSION: u32 = 1;
const CREDENTIALS_AAD: &[u8] = b"auronex-remote-access-studio:credentials:v1";
/// 主机密码最大长度（字节）。
pub const MAX_SAVED_PASSWORD_LEN: usize = 4096;

/// 本机密码存储错误（稳定错误码，不携带路径/密码/底层错误详情）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialStoreError {
    InvalidPassword,
    Storage,
    Unavailable,
}

impl CredentialStoreError {
    pub fn code(self) -> &'static str {
        match self {
            CredentialStoreError::InvalidPassword => "invalid_password",
            CredentialStoreError::Storage => "credential_unavailable",
            CredentialStoreError::Unavailable => "credential_unavailable",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            CredentialStoreError::InvalidPassword => "密码不能为空或过长，无法保存",
            CredentialStoreError::Storage => "无法写入本机保存的密码，密码未保存",
            CredentialStoreError::Unavailable => "无法读取本机保存的密码，请重新输入密码连接",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct CredentialsEnvelope {
    version: u32,
    nonce: String,
    ciphertext: String,
}

/// 进程内缓存 + 本机加密文件的已保存密码表。
pub struct SavedCredentialStore {
    data_dir: PathBuf,
    entries: Mutex<HashMap<String, String>>,
}

impl SavedCredentialStore {
    /// 从数据目录加载（文件不存在/损坏按空表处理）。返回加载错误码供调用方
    /// 记录稳定日志（不记录路径或秘密）。
    pub fn load(data_dir: PathBuf) -> (Self, Option<&'static str>) {
        let (entries, error) = match read_entries(&data_dir) {
            Ok(entries) => (entries, None),
            Err(error) => (HashMap::new(), Some(error.code())),
        };
        (
            Self {
                data_dir,
                entries: Mutex::new(entries),
            },
            error,
        )
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 读取已保存密码（仅内存缓存；文件已在启动时加载）。
    pub fn saved_password(&self, host_id: &str) -> Option<String> {
        self.lock().get(host_id).cloned()
    }

    /// 是否已保存该主机密码。
    pub fn contains(&self, host_id: &str) -> bool {
        self.lock().contains_key(host_id)
    }

    /// 保存（或覆盖）主机密码，并写入本机加密文件。写盘成功后才更新内存。
    pub fn save(&self, host_id: &str, password: &str) -> Result<(), CredentialStoreError> {
        if password.is_empty() || password.len() > MAX_SAVED_PASSWORD_LEN {
            return Err(CredentialStoreError::InvalidPassword);
        }
        let mut entries = self.lock();
        let mut next = entries.clone();
        next.insert(host_id.to_string(), password.to_string());
        write_entries(&self.data_dir, &next)?;
        *entries = next;
        Ok(())
    }

    /// 清除某主机密码并更新本机加密文件。
    pub fn delete(&self, host_id: &str) -> Result<(), CredentialStoreError> {
        let mut entries = self.lock();
        if !entries.contains_key(host_id) {
            return Ok(());
        }
        let mut next = entries.clone();
        next.remove(host_id);
        write_entries(&self.data_dir, &next)?;
        *entries = next;
        Ok(())
    }

    /// 清空全部已保存密码并删除本机文件（删除本地数据时使用）。
    /// 返回是否确实删除了至少一个本机密码文件。
    pub fn clear(&self) -> Result<bool, CredentialStoreError> {
        let removed = remove_files(&self.data_dir)?;
        self.lock().clear();
        Ok(removed)
    }

    /// 仅清空内存缓存（不触碰文件）；用于删除本地数据失败/测试等场景。
    pub fn clear_memory(&self) {
        self.lock().clear();
    }
}

/// 删除本机保存的密码文件；返回是否确实删除了至少一个文件。
pub fn remove_files(data_dir: &Path) -> Result<bool, CredentialStoreError> {
    let mut removed = false;
    for name in [CREDENTIALS_FILE_NAME, CREDENTIALS_KEY_FILE_NAME] {
        match fs::remove_file(data_dir.join(name)) {
            Ok(()) => removed = true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(CredentialStoreError::Storage),
        }
    }
    Ok(removed)
}

fn read_entries(data_dir: &Path) -> Result<HashMap<String, String>, CredentialStoreError> {
    let data_path = data_dir.join(CREDENTIALS_FILE_NAME);
    if !data_path.is_file() {
        return Ok(HashMap::new());
    }
    let key = read_key(data_dir).ok_or(CredentialStoreError::Unavailable)?;
    let raw = fs::read(&data_path).map_err(|_| CredentialStoreError::Storage)?;
    let envelope: CredentialsEnvelope =
        serde_json::from_slice(&raw).map_err(|_| CredentialStoreError::Storage)?;
    if envelope.version != CREDENTIALS_VERSION {
        return Err(CredentialStoreError::Storage);
    }
    let nonce_bytes = base64::engine::general_purpose::STANDARD
        .decode(&envelope.nonce)
        .map_err(|_| CredentialStoreError::Storage)?;
    if nonce_bytes.len() != 12 {
        return Err(CredentialStoreError::Storage);
    }
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(&envelope.ciphertext)
        .map_err(|_| CredentialStoreError::Storage)?;
    let nonce: Nonce<U12> = Array::from(
        <[u8; 12]>::try_from(nonce_bytes.as_slice()).map_err(|_| CredentialStoreError::Storage)?,
    );
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| CredentialStoreError::Unavailable)?;
    let plaintext = cipher
        .decrypt(
            &nonce,
            aes_gcm::aead::Payload {
                msg: ciphertext.as_ref(),
                aad: CREDENTIALS_AAD,
            },
        )
        .map_err(|_| CredentialStoreError::Storage)?;
    serde_json::from_slice::<HashMap<String, String>>(&plaintext)
        .map_err(|_| CredentialStoreError::Storage)
}

fn write_entries(
    data_dir: &Path,
    entries: &HashMap<String, String>,
) -> Result<(), CredentialStoreError> {
    fs::create_dir_all(data_dir).map_err(|_| CredentialStoreError::Storage)?;
    let data_path = data_dir.join(CREDENTIALS_FILE_NAME);
    if entries.is_empty() {
        // 没有已保存密码时不保留密文；密钥文件一并删除。
        let _ = remove_files(data_dir);
        return Ok(());
    }
    let key = load_or_create_key(data_dir)?;
    let plaintext = serde_json::to_vec(entries).map_err(|_| CredentialStoreError::Storage)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| CredentialStoreError::Unavailable)?;
    let payload = aes_gcm::aead::Payload {
        msg: plaintext.as_ref(),
        aad: CREDENTIALS_AAD,
    };
    let nonce_bytes: [u8; 12] = Generate::generate();
    let nonce: Nonce<U12> = Array::from(nonce_bytes);
    let ciphertext = cipher
        .encrypt(&nonce, payload)
        .map_err(|_| CredentialStoreError::Storage)?;
    let envelope = CredentialsEnvelope {
        version: CREDENTIALS_VERSION,
        nonce: base64::engine::general_purpose::STANDARD.encode(nonce_bytes),
        ciphertext: base64::engine::general_purpose::STANDARD.encode(ciphertext),
    };
    let bytes = serde_json::to_vec(&envelope).map_err(|_| CredentialStoreError::Storage)?;
    write_private_file(&data_path, &bytes)
}

fn read_key(data_dir: &Path) -> Option<[u8; 32]> {
    let bytes = fs::read(data_dir.join(CREDENTIALS_KEY_FILE_NAME)).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Some(key)
}

fn load_or_create_key(data_dir: &Path) -> Result<[u8; 32], CredentialStoreError> {
    if let Some(key) = read_key(data_dir) {
        return Ok(key);
    }
    // 全新安装或密钥文件损坏：生成新的随机密钥；旧密文（若有）已不可读，
    // 会在下一次保存时被新密文覆盖（不提供明文回退）。
    let key: [u8; 32] = Generate::generate();
    write_private_file(&data_dir.join(CREDENTIALS_KEY_FILE_NAME), &key)?;
    Ok(key)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), CredentialStoreError> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|_| CredentialStoreError::Storage)?;
        file.write_all(bytes)
            .map_err(|_| CredentialStoreError::Storage)?;
        let _ = file.sync_all();
        fs::rename(&tmp, path).map_err(|_| CredentialStoreError::Storage)?;
    }
    #[cfg(not(unix))]
    {
        fs::write(&tmp, bytes).map_err(|_| CredentialStoreError::Storage)?;
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|_| CredentialStoreError::Storage)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-credentials-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn saved_password_round_trips_encrypted_without_plaintext() {
        let dir = temp_dir("roundtrip");
        let (store, error) = SavedCredentialStore::load(dir.clone());
        assert_eq!(error, None);
        store.save("h-1", "s3cret-pass").expect("save");
        let data = fs::read(dir.join(CREDENTIALS_FILE_NAME)).expect("encrypted file");
        let key = fs::read(dir.join(CREDENTIALS_KEY_FILE_NAME)).expect("key file");
        assert_eq!(key.len(), 32);
        assert!(!String::from_utf8_lossy(&data).contains("s3cret-pass"));
        assert!(!String::from_utf8_lossy(&key).contains("s3cret-pass"));
        // 模拟应用重启：重新加载文件可读取密码。
        let (reloaded, error) = SavedCredentialStore::load(dir.clone());
        assert_eq!(error, None);
        assert_eq!(
            reloaded.saved_password("h-1").as_deref(),
            Some("s3cret-pass")
        );
        assert!(!reloaded.contains("other"));
        reloaded.delete("h-1").expect("delete");
        assert!(!dir.join(CREDENTIALS_FILE_NAME).exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // 删除后密钥文件也应移除；重新保存时重新生成。
            assert!(!dir.join(CREDENTIALS_KEY_FILE_NAME).exists());
            store.save("h-1", "again").expect("save");
            let mode = fs::metadata(dir.join(CREDENTIALS_KEY_FILE_NAME))
                .expect("meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
            let data_mode = fs::metadata(dir.join(CREDENTIALS_FILE_NAME))
                .expect("meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(data_mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tampered_or_corrupt_file_never_falls_back_to_plaintext() {
        let dir = temp_dir("tamper");
        let (store, _) = SavedCredentialStore::load(dir.clone());
        store.save("h-1", "pw").expect("save");
        let data_path = dir.join(CREDENTIALS_FILE_NAME);
        let mut raw = fs::read(&data_path).expect("read");
        let last = raw.len() - 2;
        raw[last] ^= 0x01;
        fs::write(&data_path, raw).expect("write tampered");
        let (reloaded, error) = SavedCredentialStore::load(dir.clone());
        assert!(error.is_some(), "tampered ciphertext must be reported");
        assert_eq!(reloaded.saved_password("h-1"), None);
        // 密钥丢失同样不可读，且不会回退明文。
        let dir2 = temp_dir("missing-key");
        let (store2, _) = SavedCredentialStore::load(dir2.clone());
        store2.save("h-1", "pw2").expect("save");
        fs::remove_file(dir2.join(CREDENTIALS_KEY_FILE_NAME)).expect("remove key");
        let (reloaded2, error2) = SavedCredentialStore::load(dir2.clone());
        assert!(error2.is_some());
        assert_eq!(reloaded2.saved_password("h-1"), None);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn rejects_empty_and_oversized_passwords() {
        let dir = temp_dir("validate");
        let (store, _) = SavedCredentialStore::load(dir.clone());
        assert_eq!(
            store.save("h-1", "").unwrap_err(),
            CredentialStoreError::InvalidPassword
        );
        let oversized = "x".repeat(MAX_SAVED_PASSWORD_LEN + 1);
        assert_eq!(
            store.save("h-1", &oversized).unwrap_err(),
            CredentialStoreError::InvalidPassword
        );
        assert!(!dir.join(CREDENTIALS_FILE_NAME).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_removes_all_files_and_entries() {
        let dir = temp_dir("clear");
        let (store, _) = SavedCredentialStore::load(dir.clone());
        store.save("h-1", "a").expect("save");
        store.save("h-2", "b").expect("save");
        assert!(store.clear().expect("clear"));
        assert!(!dir.join(CREDENTIALS_FILE_NAME).exists());
        assert!(!dir.join(CREDENTIALS_KEY_FILE_NAME).exists());
        let (reloaded, error) = SavedCredentialStore::load(dir.clone());
        assert_eq!(error, None);
        assert_eq!(reloaded.saved_password("h-1"), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
