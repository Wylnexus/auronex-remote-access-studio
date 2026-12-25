//! 未完成 SFTP 传输日志（阶段 9 / RT-11-15）。
//!
//! 传输任务入队后写入 `<app data>/sftp-inflight.json`（JSON 数组，原子写
//! tmp + rename，Unix 0600，最多 256 条）；任务开始时标 `running`，到达
//! 终态或用户取消后移除。异常退出（崩溃/强杀）时文件保留，下次启动由
//! [`take_unfinished`] 读取并转换为 [`UnfinishedTransfer`] 报告项，随后清空
//! 该文件。
//!
//! 语义（PRD §11 / RT-11-15）：
//! - 不恢复 SSH 会话，不自动续传/重试；
//! - `queued` / `running` 任务标记为 `interrupted`；未知阶段标记 `unknown`；
//! - 仅下载任务检查本地 `.auronex-part` 不完整文件是否仍存在，不清理不完整
//!   文件，交由用户处理。
//!
//! 日志文件只含任务标识、主机/会话标识与目标路径，不含密码、token、终端
//! 输出或凭据。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::domain::transfer::partial_path;
use crate::telemetry::startup::UnfinishedTransfer;

/// SFTP 未完成传输日志文件名（位于应用数据目录下）。
pub const INFLIGHT_FILE_NAME: &str = "sftp-inflight.json";
/// 日志条目上限（候选值）；超过后新任务不再写入，防止文件无界增长。
pub const MAX_INFLIGHT_ENTRIES: usize = 256;
/// 读取上限（1 MiB）：超过视为损坏/异常文件并忽略，避免无界读入内存。
const MAX_JOURNAL_READ_BYTES: u64 = 1_048_576;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 单条未完成传输记录（序列化为 camelCase，与启动报告/前端字段对齐）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InflightTransfer {
    pub task_id: String,
    /// `upload` | `download`
    pub kind: String,
    pub host_id: String,
    pub session_id: Option<String>,
    pub remote_path: String,
    pub local_path: Option<String>,
    /// `queued` | `running`（`mark_running` 后）；异常退出后由启动映射解释。
    pub phase: String,
}

/// 进行中的 SFTP 传输日志：内存列表 + 原子持久化。
///
/// 所有方法都不返回错误：日志写入失败不得影响传输入队/取消/完成
/// （RT-11-18 的"日志失败不阻塞"同样适用于恢复日志）。
pub struct InflightJournal {
    path: PathBuf,
    entries: Mutex<Vec<InflightTransfer>>,
}

impl InflightJournal {
    /// 读取现有日志（文件缺失/损坏/超限一律视为空，不 panic）。
    pub fn load(path: PathBuf) -> Self {
        let entries = read_entries(&path);
        InflightJournal {
            path,
            entries: Mutex::new(entries),
        }
    }

    /// 添加一条记录（同 `task_id` 覆盖旧记录；达到上限后丢弃新任务）。
    pub fn add(&self, entry: InflightTransfer) {
        let mut guard = self.lock_entries();
        if let Some(existing) = guard
            .iter_mut()
            .find(|existing| existing.task_id == entry.task_id)
        {
            *existing = entry;
        } else {
            if guard.len() >= MAX_INFLIGHT_ENTRIES {
                return;
            }
            guard.push(entry);
        }
        persist(&self.path, &guard);
    }

    /// 将任务标记为 `running`（任务不存在则忽略）。
    pub fn mark_running(&self, task_id: &str) {
        let mut guard = self.lock_entries();
        let mut changed = false;
        for entry in guard.iter_mut() {
            if entry.task_id == task_id && entry.phase != "running" {
                entry.phase = "running".to_string();
                changed = true;
            }
        }
        if changed {
            persist(&self.path, &guard);
        }
    }

    /// 移除任务记录（到达终态/取消后调用；任务不存在则忽略）。
    pub fn remove(&self, task_id: &str) {
        let mut guard = self.lock_entries();
        let before = guard.len();
        guard.retain(|entry| entry.task_id != task_id);
        if guard.len() != before {
            persist(&self.path, &guard);
        }
    }

    /// 当前记录快照（内存态，测试/诊断用）。
    pub fn entries(&self) -> Vec<InflightTransfer> {
        self.lock_entries().clone()
    }

    /// 日志文件路径（测试/诊断用）。
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock_entries(&self) -> std::sync::MutexGuard<'_, Vec<InflightTransfer>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 启动时消费未完成传输日志：读取现有记录并转换为
/// [`UnfinishedTransfer`] 列表，然后删除日志文件（清空）。
///
/// 文件缺失/损坏时返回空列表，并尽力删除损坏文件。任何失败都不 panic。
pub fn take_unfinished(path: &Path) -> Vec<UnfinishedTransfer> {
    let journal = InflightJournal::load(path.to_path_buf());
    let entries = journal.entries();
    // 消费后清空：无论内容是否可解析，都不应让同一批记录在下次启动重复提示。
    let _ = fs::remove_file(path);
    entries
        .into_iter()
        .map(|entry| {
            // queued/running 均未完成 → interrupted；未知阶段不能假定结果 → unknown。
            let status = match entry.phase.as_str() {
                "queued" | "running" | "interrupted" => "interrupted",
                _ => "unknown",
            };
            // 只有下载会在本地保留 .auronex-part 不完整文件；上传的临时文件在
            // 远端。本地路径不存在或为空时不误报 partial_file。
            let partial_file = entry.kind == "download"
                && entry
                    .local_path
                    .as_deref()
                    .is_some_and(|local_path| Path::new(&partial_path(local_path)).is_file());
            UnfinishedTransfer {
                task_id: entry.task_id,
                kind: entry.kind,
                host_id: entry.host_id,
                local_path: entry.local_path,
                remote_path: entry.remote_path,
                status: status.to_string(),
                partial_file,
            }
        })
        .collect()
}

fn read_entries(path: &Path) -> Vec<InflightTransfer> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(_) => return Vec::new(),
    };
    if !metadata.is_file() || metadata.len() > MAX_JOURNAL_READ_BYTES {
        return Vec::new();
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return Vec::new(),
    };
    if bytes.len() as u64 > MAX_JOURNAL_READ_BYTES {
        return Vec::new();
    }
    match serde_json::from_slice::<Vec<InflightTransfer>>(&bytes) {
        Ok(mut entries) => {
            entries.truncate(MAX_INFLIGHT_ENTRIES);
            entries
        }
        // 损坏/非数组/字段类型不符：整体忽略，不 panic、不阻塞启动。
        Err(_) => Vec::new(),
    }
}

/// 原子写入日志：同目录临时文件（0600）→ sync → rename；失败清理临时文件。
fn persist(path: &Path, entries: &[InflightTransfer]) {
    let Ok(bytes) = serde_json::to_vec(entries) else {
        return;
    };
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let Some(file_name) = path.file_name() else {
        return;
    };
    let unique = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(
        ".{}.tmp-{}-{}",
        file_name.to_string_lossy(),
        std::process::id(),
        unique
    ));
    let result = (|| -> bool {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let Ok(mut file) = options.open(&temp) else {
            return false;
        };
        if file.write_all(&bytes).is_err() {
            return false;
        }
        if file.sync_all().is_err() {
            return false;
        }
        drop(file);
        fs::rename(&temp, path).is_ok()
    })();
    if !result {
        let _ = fs::remove_file(&temp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::sftp::SftpManager;
    use crate::storage::Database;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let unique = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-inflight-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn transfer(task_id: &str, kind: &str, phase: &str) -> InflightTransfer {
        InflightTransfer {
            task_id: task_id.to_string(),
            kind: kind.to_string(),
            host_id: "h-1".to_string(),
            session_id: Some("sftp-session-1".to_string()),
            remote_path: "/srv/data/file.bin".to_string(),
            local_path: Some("/tmp/downloads/file.bin".to_string()),
            phase: phase.to_string(),
        }
    }

    fn journal_entries(path: &Path) -> Vec<InflightTransfer> {
        let raw = fs::read_to_string(path).expect("read journal");
        serde_json::from_str(&raw).expect("journal is a json array")
    }

    #[test]
    fn add_persists_camel_case_json_and_reloads() {
        let dir = temp_dir("add");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let journal = InflightJournal::load(path.clone());
        assert!(journal.entries().is_empty(), "missing file => empty");

        journal.add(transfer("task-1", "upload", "queued"));
        journal.add(transfer("task-2", "download", "queued"));
        assert!(path.is_file(), "journal file appears after add");

        let raw = fs::read_to_string(&path).expect("raw journal");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("json");
        let array = value.as_array().expect("array");
        assert_eq!(array.len(), 2);
        assert_eq!(array[0]["taskId"], "task-1");
        assert_eq!(array[0]["kind"], "upload");
        assert_eq!(array[0]["hostId"], "h-1");
        assert_eq!(array[0]["sessionId"], "sftp-session-1");
        assert_eq!(array[0]["remotePath"], "/srv/data/file.bin");
        assert_eq!(array[0]["localPath"], "/tmp/downloads/file.bin");
        assert_eq!(array[0]["phase"], "queued");
        assert!(array[0].get("task_id").is_none());

        let reloaded = InflightJournal::load(path.clone());
        assert_eq!(reloaded.entries(), journal.entries());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mark_running_and_remove_update_persisted_file() {
        let dir = temp_dir("update");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let journal = InflightJournal::load(path.clone());
        journal.add(transfer("task-1", "upload", "queued"));
        journal.add(transfer("task-2", "download", "queued"));

        journal.mark_running("task-1");
        let entries = journal_entries(&path);
        assert_eq!(entries[0].phase, "running");
        assert_eq!(entries[1].phase, "queued");
        // 未知任务不影响现有记录。
        journal.mark_running("unknown-task");
        assert_eq!(journal_entries(&path), entries);

        journal.remove("task-1");
        let entries = journal_entries(&path);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].task_id, "task-2");
        journal.remove("task-2");
        assert_eq!(journal_entries(&path), Vec::<InflightTransfer>::new());
        journal.remove("never-existed");
        assert_eq!(journal_entries(&path), Vec::<InflightTransfer>::new());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_replaces_duplicate_task_id_without_growing() {
        let dir = temp_dir("duplicate");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let journal = InflightJournal::load(path.clone());
        journal.add(transfer("task-1", "upload", "queued"));
        let mut updated = transfer("task-1", "upload", "running");
        updated.remote_path = "/srv/other.bin".to_string();
        journal.add(updated);
        let entries = journal_entries(&path);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].phase, "running");
        assert_eq!(entries[0].remote_path, "/srv/other.bin");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_enforces_entry_limit_of_256() {
        let dir = temp_dir("limit");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let journal = InflightJournal::load(path.clone());
        for index in 0..(MAX_INFLIGHT_ENTRIES + 10) {
            journal.add(transfer(&format!("t-{index}"), "upload", "queued"));
        }
        let entries = journal_entries(&path);
        assert_eq!(entries.len(), MAX_INFLIGHT_ENTRIES);
        assert_eq!(entries[0].task_id, "t-0");
        assert_eq!(
            entries[MAX_INFLIGHT_ENTRIES - 1].task_id,
            format!("t-{}", MAX_INFLIGHT_ENTRIES - 1)
        );
        assert!(!entries.iter().any(|entry| entry.task_id == "t-256"));
        // 已有任务仍可更新（不因满额被拒绝）。
        journal.mark_running("t-0");
        assert_eq!(journal_entries(&path)[0].phase, "running");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_ignores_missing_and_corrupt_journals() {
        let dir = temp_dir("corrupt");
        let path = dir.join(INFLIGHT_FILE_NAME);
        assert!(InflightJournal::load(path.clone()).entries().is_empty());

        for content in [
            "not json",
            "{}",
            r#"[{"taskId": 1}]"#,
            r#"[{"taskId":"t","kind":"upload"}]"#,
            "",
        ] {
            fs::write(&path, content).expect("write corrupt journal");
            assert!(
                InflightJournal::load(path.clone()).entries().is_empty(),
                "content {content:?}"
            );
        }

        // 超大文件（> 1 MiB）视为异常并忽略。
        let huge = vec![b' '; (MAX_JOURNAL_READ_BYTES + 16) as usize];
        fs::write(&path, &huge).expect("write huge");
        assert!(InflightJournal::load(path.clone()).entries().is_empty());

        // 损坏文件之后仍可正常 add 并从空开始重写。
        let journal = InflightJournal::load(path.clone());
        journal.add(transfer("t-1", "upload", "queued"));
        assert_eq!(journal_entries(&path).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_truncates_oversized_entry_array() {
        let dir = temp_dir("load-truncate");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let many: Vec<InflightTransfer> = (0..(MAX_INFLIGHT_ENTRIES + 20))
            .map(|index| transfer(&format!("t-{index}"), "download", "queued"))
            .collect();
        fs::write(&path, serde_json::to_vec(&many).expect("serialize")).expect("write");
        let loaded = InflightJournal::load(path.clone());
        assert_eq!(loaded.entries().len(), MAX_INFLIGHT_ENTRIES);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn journal_file_is_owner_only_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let journal = InflightJournal::load(path.clone());
        journal.add(transfer("t-1", "upload", "queued"));
        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn take_unfinished_maps_phases_and_checks_download_partial_files() {
        let dir = temp_dir("take");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let downloads = dir.join("downloads");
        fs::create_dir_all(&downloads).expect("downloads dir");

        // 下载 partial 存在；上传即使同名 .auronex-part 存在也不算本地不完整文件。
        let local_with_partial = downloads.join("report.txt");
        let local_without_partial = downloads.join("other.txt");
        let upload_target = downloads.join("upload.bin");
        fs::write(
            partial_path(&local_with_partial.to_string_lossy()),
            b"partial",
        )
        .expect("write partial");
        fs::write(partial_path(&upload_target.to_string_lossy()), b"partial")
            .expect("write upload partial");

        let mut queued_download = transfer("t-dl-queued", "download", "queued");
        queued_download.local_path = Some(local_with_partial.to_string_lossy().to_string());
        let mut running_download = transfer("t-dl-running", "download", "running");
        running_download.local_path = Some(local_without_partial.to_string_lossy().to_string());
        let mut queued_upload = transfer("t-ul-queued", "upload", "queued");
        queued_upload.local_path = Some(upload_target.to_string_lossy().to_string());
        let mut running_upload = transfer("t-ul-running", "upload", "running");
        running_upload.local_path = None;
        let mut weird_phase = transfer("t-weird", "download", "paused");
        weird_phase.local_path = None;
        let mut no_local = transfer("t-no-local", "download", "running");
        no_local.local_path = None;

        let journal = InflightJournal::load(path.clone());
        for entry in [
            queued_download,
            running_download,
            queued_upload,
            running_upload,
            weird_phase,
            no_local,
        ] {
            journal.add(entry);
        }

        let unfinished = take_unfinished(&path);
        assert!(!path.exists(), "journal is consumed and deleted");
        assert_eq!(unfinished.len(), 6);

        // queued / running → interrupted；未知阶段 → unknown。
        assert_eq!(unfinished[0].task_id, "t-dl-queued");
        assert_eq!(unfinished[0].status, "interrupted");
        assert!(unfinished[0].partial_file, "download partial exists");
        assert_eq!(unfinished[0].kind, "download");
        assert_eq!(unfinished[0].host_id, "h-1");
        assert_eq!(unfinished[0].remote_path, "/srv/data/file.bin");

        assert_eq!(unfinished[1].task_id, "t-dl-running");
        assert_eq!(unfinished[1].status, "interrupted");
        assert!(!unfinished[1].partial_file, "no partial file on disk");

        assert_eq!(unfinished[2].task_id, "t-ul-queued");
        assert_eq!(unfinished[2].status, "interrupted");
        assert!(
            !unfinished[2].partial_file,
            "upload partial lives on the remote side, never reported as local partial"
        );

        assert_eq!(unfinished[3].task_id, "t-ul-running");
        assert_eq!(unfinished[3].status, "interrupted");
        assert!(!unfinished[3].partial_file);
        assert_eq!(unfinished[3].local_path, None);

        assert_eq!(unfinished[4].task_id, "t-weird");
        assert_eq!(unfinished[4].status, "unknown");
        assert!(!unfinished[4].partial_file);

        assert_eq!(unfinished[5].task_id, "t-no-local");
        assert_eq!(unfinished[5].status, "interrupted");
        assert!(!unfinished[5].partial_file);

        // 再次消费：文件已删除，返回空。
        assert!(take_unfinished(&path).is_empty());

        // partial 文件本身必须保留，不由恢复流程清理。
        assert!(Path::new(&partial_path(&local_with_partial.to_string_lossy())).is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn take_unfinished_returns_empty_for_missing_or_corrupt_journal() {
        let dir = temp_dir("take-corrupt");
        let path = dir.join(INFLIGHT_FILE_NAME);
        assert!(take_unfinished(&path).is_empty(), "missing journal");

        fs::write(&path, b"corrupt journal").expect("write corrupt");
        assert!(take_unfinished(&path).is_empty(), "corrupt journal ignored");
        assert!(!path.exists(), "corrupt journal consumed/deleted");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn take_unfinished_does_not_treat_missing_local_path_as_partial() {
        let dir = temp_dir("take-no-local");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let mut entry = transfer("t-1", "download", "queued");
        entry.local_path = None;
        InflightJournal::load(path.clone()).add(entry);
        let unfinished = take_unfinished(&path);
        assert_eq!(unfinished.len(), 1);
        assert!(!unfinished[0].partial_file);
        assert_eq!(unfinished[0].local_path, None);
        let _ = fs::remove_dir_all(&dir);
    }

    // ---------- SftpManager 钩子 ----------

    #[test]
    fn manager_enqueue_writes_journal_and_cancel_or_remove_clears_entry() {
        let dir = temp_dir("manager");
        let path = dir.join(INFLIGHT_FILE_NAME);
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let manager = SftpManager::with_journal(db, path.clone());

        let upload_id = manager
            .enqueue_upload("sftp-1", "h-1", "/srv/up.bin", "/local/up.bin".to_string())
            .expect("enqueue upload");
        assert!(path.is_file(), "enqueue upload writes journal");
        let entries = journal_entries(&path);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].task_id, upload_id);
        assert_eq!(entries[0].kind, "upload");
        assert_eq!(entries[0].phase, "queued");
        assert_eq!(entries[0].session_id.as_deref(), Some("sftp-1"));
        assert_eq!(entries[0].remote_path, "/srv/up.bin");
        assert_eq!(entries[0].local_path.as_deref(), Some("/local/up.bin"));

        let download_id = manager
            .enqueue_download(
                "sftp-1",
                "h-1",
                "/srv/down.bin",
                "/local/down.bin".to_string(),
            )
            .expect("enqueue download");
        let entries = journal_entries(&path);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].task_id, download_id);
        assert_eq!(entries[1].kind, "download");

        // 取消 queued 任务 → 记录移除。
        manager.cancel_task(&upload_id).expect("cancel upload");
        let entries = journal_entries(&path);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].task_id, download_id);

        // 直接调用 manager 的 journal 钩子（finalize 等路径共用）。
        manager.journal_mark_running(&download_id);
        assert_eq!(journal_entries(&path)[0].phase, "running");
        manager.journal_remove(&download_id);
        assert_eq!(journal_entries(&path), Vec::<InflightTransfer>::new());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manager_without_journal_keeps_existing_behavior() {
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let manager = SftpManager::new(db);
        let id = manager
            .enqueue_upload("sftp-1", "h-1", "/srv/up.bin", "/local/up.bin".to_string())
            .expect("enqueue");
        // 无 journal 时钩子都是安全的空操作。
        manager.journal_mark_running(&id);
        manager.journal_remove(&id);
        manager.cancel_task(&id).expect("cancel");
        assert_eq!(manager.task_list().len(), 1);
    }
}
