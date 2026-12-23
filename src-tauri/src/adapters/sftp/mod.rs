//! SFTP 会话与路径安全（PRD §10.1 / RT-10-*）。
//!
//! - 每 session 一个独立 SFTP 子系统连接（RT-10-01）；
//! - 远端路径 POSIX 规范化 + traversal 防护，保留空格/中文/特殊字符
//!   （RT-10-05）；
//! - 断连后列表标 stale，禁止基于 stale 执行写操作（RT-10-04）；
//! - 隐藏文件默认关闭（RT-10-06）。

use russh_sftp::client::SftpSession;
use russh_sftp::protocol::FileType;

use crate::storage::error::StorageError;

/// 规范化远端 POSIX 路径：解析 `.` / `..`、折叠重复 `/`、拒绝 traversal
/// 越出根、保留空格与 Unicode（RT-10-05）。`base` 为绝对起点。
pub fn normalize_remote_path(base: &str, relative: &str) -> Result<String, StorageError> {
    if base.is_empty() || !base.starts_with('/') {
        return Err(StorageError::Validation("remote_path_base".to_string()));
    }
    let joined = if relative.starts_with('/') {
        relative.to_string()
    } else {
        format!("{}/{}", base.trim_end_matches('/'), relative)
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let normalized = format!("/{}", parts.join("/"));
    // ".." 越出根：parts 会被耗尽，路径仍以 / 开头——这是安全的根回落，
    // 但连续 .. 不允许把路径变成本地机器路径或包含反斜杠。
    if normalized.contains('\\') {
        return Err(StorageError::Validation(
            "remote_path_backslash".to_string(),
        ));
    }
    Ok(normalized)
}

/// 校验"单个目录名"（RT-10-02）：不允许路径分隔符、不允许 `..`、非空。
pub fn validate_single_component(name: &str) -> Result<(), StorageError> {
    if name.is_empty() {
        return Err(StorageError::Validation("name_empty".to_string()));
    }
    if name.contains('/') || name.contains('\\') {
        return Err(StorageError::Validation("name_separator".to_string()));
    }
    if name == "." || name == ".." {
        return Err(StorageError::Validation("name_dot".to_string()));
    }
    Ok(())
}

/// 一个目录列表条目（序列化给前端；无秘密字段）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SftpEntry {
    pub name: String,
    /// `dir` | `file` | `symlink` | `other`
    pub kind: String,
    pub size: Option<u64>,
    pub modified_at: Option<i64>,
    /// 只读显示的权限串（如 `rwxr-xr-x`），PRD §10.1。
    pub permissions: String,
}

/// 从 russh 的 FileType/权限位生成只读权限串（仅展示用）。
fn permission_string(mode_bits: u32) -> String {
    // Unix 三组九位：owner/group/other × r/w/x（从高位到低位）。
    const CHARS: [char; 3] = ['r', 'w', 'x'];
    let mut out = String::with_capacity(9);
    for shift in [6u32, 3, 0] {
        for bit in [2u32, 1, 0] {
            let enabled = (mode_bits >> (shift + bit)) & 1 == 1;
            out.push(if enabled {
                CHARS[2 - bit as usize]
            } else {
                '-'
            });
        }
    }
    out
}

/// 从 russh 条目转换为安全的展示结构。
pub fn entry_from_dir_entry(
    name: String,
    file_type: FileType,
    size: Option<u64>,
    mtime: Option<u32>,
    permissions: Option<u32>,
) -> SftpEntry {
    let kind = match file_type {
        FileType::Dir => "dir",
        FileType::File => "file",
        FileType::Symlink => "symlink",
        FileType::Other => "other",
    }
    .to_string();
    SftpEntry {
        name,
        kind,
        size,
        modified_at: mtime.map(|seconds| seconds as i64),
        permissions: permissions
            .map(permission_string)
            .unwrap_or_else(|| "---------".to_string()),
    }
}

/// 列表状态（路径、条目、stale 标记），不依赖网络会话，可独立测试
/// （RT-10-01/04/06）。
pub struct SftpListState {
    pub current_path: String,
    pub entries: Vec<SftpEntry>,
    pub stale: bool,
}

impl SftpListState {
    pub fn new(root: String) -> Self {
        SftpListState {
            current_path: root,
            entries: Vec::new(),
            stale: false,
        }
    }

    /// 用远端读取结果填充列表：目录优先、按名称排序（RT-10-01）。
    pub fn apply_entries(&mut self, path: &str, mut entries: Vec<SftpEntry>) -> usize {
        entries.sort_by(|a, b| {
            let dir_a = a.kind == "dir";
            let dir_b = b.kind == "dir";
            dir_b.cmp(&dir_a).then_with(|| a.name.cmp(&b.name))
        });
        let count = entries.len();
        self.current_path = normalize_remote_path(&self.current_path, path)
            .unwrap_or_else(|_| self.current_path.clone());
        self.entries = entries;
        self.stale = false;
        count
    }

    /// 标记列表为 stale（断连后允许查看，禁止写，RT-10-04）。
    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// 写操作前校验列表不是 stale（RT-10-04：stale 禁写）。
    pub fn ensure_not_stale(&self) -> Result<(), StorageError> {
        if self.stale {
            return Err(StorageError::Validation("sftp_stale_list".to_string()));
        }
        Ok(())
    }
}

/// 一个 SFTP 会话：连接 + 列表状态。`session` 由真实连接构造（阶段 7
/// 命令层），本模块只持有引用。
pub struct SftpSessionState {
    pub session: SftpSession,
    pub list: SftpListState,
}

impl SftpSessionState {
    pub fn new(session: SftpSession, root: String) -> Self {
        SftpSessionState {
            session,
            list: SftpListState::new(root),
        }
    }

    /// 进入目录（只读取该目录，不递归，RT-10-01）。隐藏文件默认过滤
    /// 由调用方决定（RT-10-06）。
    pub async fn list_dir(&mut self, path: &str, show_hidden: bool) -> Result<usize, StorageError> {
        let normalized = normalize_remote_path(&self.list.current_path, path)?;
        let read = self
            .session
            .read_dir(&normalized)
            .await
            .map_err(|_| StorageError::Validation("sftp_list_failed".to_string()))?;
        let mut entries = Vec::new();
        for entry in read {
            let metadata = entry.metadata();
            let name = entry.file_name().to_string();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            entries.push(entry_from_dir_entry(
                name,
                entry.file_type(),
                metadata.size,
                metadata.mtime,
                metadata.permissions,
            ));
        }
        let count = self.list.apply_entries(&normalized, entries);
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_resolves_dot_and_dotdot() {
        assert_eq!(
            normalize_remote_path("/home/user", ".").expect("ok"),
            "/home/user"
        );
        assert_eq!(
            normalize_remote_path("/home/user", "docs/./notes").expect("ok"),
            "/home/user/docs/notes"
        );
        assert_eq!(
            normalize_remote_path("/home/user", "../other").expect("ok"),
            "/home/other"
        );
        assert_eq!(
            normalize_remote_path("/home/user", "/etc/passwd").expect("ok"),
            "/etc/passwd"
        );
    }

    #[test]
    fn normalize_folds_duplicate_slashes() {
        assert_eq!(
            normalize_remote_path("/home//user///", "sub").expect("ok"),
            "/home/user/sub"
        );
    }

    #[test]
    fn normalize_clamps_at_root_never_escapes() {
        // 连续 .. 越出根：回落到根，不产生相对路径
        assert_eq!(
            normalize_remote_path("/home/user", "../../../../..").expect("ok"),
            "/"
        );
        assert_eq!(
            normalize_remote_path("/", "../../../etc").expect("ok"),
            "/etc"
        );
    }

    #[test]
    fn normalize_preserves_spaces_unicode_and_dots_in_names() {
        assert_eq!(
            normalize_remote_path("/data", "我的 文件 (v2)/报告.txt").expect("ok"),
            "/data/我的 文件 (v2)/报告.txt"
        );
        assert_eq!(
            normalize_remote_path("/data", "file.v1.2.tar.gz").expect("ok"),
            "/data/file.v1.2.tar.gz"
        );
    }

    #[test]
    fn normalize_rejects_backslash_and_bad_base() {
        assert!(normalize_remote_path("/data", "..\\windows").is_err());
        assert!(normalize_remote_path("relative/base", "x").is_err());
        assert!(normalize_remote_path("", "x").is_err());
    }

    #[test]
    fn single_component_validation() {
        assert!(validate_single_component("newdir").is_ok());
        assert!(validate_single_component("带空格 dir").is_ok());
        assert!(validate_single_component("").is_err());
        assert!(validate_single_component("a/b").is_err());
        assert!(validate_single_component("a\\b").is_err());
        assert!(validate_single_component(".").is_err());
        assert!(validate_single_component("..").is_err());
        // 隐藏文件名是合法的单组件
        assert!(validate_single_component(".hidden").is_ok());
    }

    #[test]
    fn permission_string_matches_unix_layout() {
        assert_eq!(permission_string(0o755), "rwxr-xr-x");
        assert_eq!(permission_string(0o644), "rw-r--r--");
        assert_eq!(permission_string(0o000), "---------");
        assert_eq!(permission_string(0o777), "rwxrwxrwx");
    }

    #[test]
    fn entry_conversion_maps_kind_and_fields() {
        let entry = entry_from_dir_entry(
            "notes.txt".to_string(),
            FileType::File,
            Some(1234),
            Some(1_700_000_000),
            Some(0o644),
        );
        assert_eq!(entry.kind, "file");
        assert_eq!(entry.size, Some(1234));
        assert_eq!(entry.modified_at, Some(1_700_000_000));
        assert_eq!(entry.permissions, "rw-r--r--");

        let dir = entry_from_dir_entry("src".to_string(), FileType::Dir, None, None, Some(0o755));
        assert_eq!(dir.kind, "dir");
        assert_eq!(dir.size, None);
    }

    #[test]
    fn stale_list_blocks_writes() {
        let mut state = SftpListState::new("/".to_string());
        state.ensure_not_stale().expect("fresh list writable");
        state.mark_stale();
        let error = state
            .ensure_not_stale()
            .expect_err("stale list must block writes");
        assert!(
            matches!(error, StorageError::Validation(ref field) if field == "sftp_stale_list"),
            "got {error:?}"
        );
    }

    #[test]
    fn list_state_tracks_path_and_staleness() {
        let mut state = SftpListState::new("/home".to_string());
        let count = state.apply_entries(
            "docs",
            vec![
                entry_from_dir_entry("z.txt".to_string(), FileType::File, Some(1), None, None),
                entry_from_dir_entry("a_dir".to_string(), FileType::Dir, None, None, None),
                entry_from_dir_entry(".hidden".to_string(), FileType::File, Some(2), None, None),
            ],
        );
        // apply_entries 不过滤隐藏文件（过滤由 list_dir 的调用方决定）
        assert_eq!(count, 3);
        assert_eq!(state.current_path, "/home/docs");
        assert!(!state.stale);
        // 目录优先；目录内按名称排序，"." 开头的 hidden 排在字母前
        assert_eq!(state.entries[0].name, "a_dir");
        assert_eq!(state.entries[1].name, ".hidden");
        assert_eq!(state.entries[2].name, "z.txt");
    }

    #[test]
    fn apply_entries_clears_stale_flag() {
        let mut state = SftpListState::new("/".to_string());
        state.mark_stale();
        state.apply_entries(".", Vec::new());
        assert!(!state.stale, "a fresh listing clears the stale flag");
    }
}

pub mod manager;
pub use manager::{SftpConnection, SftpError, SftpManager};

pub mod inflight;
pub mod transfer;
