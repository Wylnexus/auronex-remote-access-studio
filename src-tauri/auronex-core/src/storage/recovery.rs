//! 数据库检查、备份、恢复与删除本地数据（阶段 9 / RT-11-16、RT-11-23）。
//!
//! 原则（SECURITY §8 / PRD §11）：
//! - 疑似损坏/不兼容的数据库**保留原文件**，不自动重建或覆盖；由用户选择
//!   检查、从备份恢复或重试；
//! - 恢复前保留原数据库（含 `-wal`/`-shm`）为 `<db>.pre-restore-<UTC>` 副本；
//!   新库先在临时文件完成迁移、恢复与 `PRAGMA integrity_check`，再原子
//!   rename 到目标位置；任一步失败尽力回滚原文件；
//! - 备份只包含主机白名单字段（无密码/私钥/passphrase/OS 凭据），写入采用
//!   原子 rename，Unix 0600；默认只保留最新 10 个（Q-13 同类候选值）；
//! - 删除本地数据只删除本应用数据（数据库/日志/备份/SFTP 未完成记录），
//!   保留 `runtime.marker`、私钥、SSH config、远端数据与 OS 凭据；必须由
//!   前端完成明确选择 + 二次确认后才调用。
//!
//! 错误信息只返回稳定短码与简短中文原因，不包含完整用户路径或秘密。

use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use rusqlite::OpenFlags;
use serde::Serialize;

use crate::adapters::sftp::inflight::INFLIGHT_FILE_NAME;
use crate::storage::backup::{self, MAX_BACKUP_BYTES};
use crate::storage::database::Database;
use crate::storage::error::StorageError;
use crate::telemetry::exit_marker::format_utc_iso;
use crate::telemetry::log_store::LOG_FILE_NAME;

/// 自动备份最多保留的最新数量（候选值，随 Q-13 一起待确认）。
pub const CANDIDATE_MAX_BACKUPS: usize = 10;
/// 备份文件名前缀：`auronex-backup-YYYYMMDD-HHMMSS.json`。
pub const BACKUP_FILE_PREFIX: &str = "auronex-backup-";
/// 备份文件扩展名。
pub const BACKUP_FILE_SUFFIX: &str = ".json";
/// 备份名称最大长度（字符）。
pub const MAX_BACKUP_NAME_LEN: usize = 64;
/// 应用数据库固定文件名（`RuntimePaths::from_data_dir` 同源约定）。
pub const DB_FILE_NAME: &str = "auronex.sqlite";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 数据库打开失败的稳定分类（前端据此显示中文原因并提供恢复入口）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DbFailureCode {
    DatabaseCorrupt,
    DatabaseTooNew,
    DatabaseBusy,
    DatabaseIo,
    Unknown,
}

impl DbFailureCode {
    /// 稳定错误码（snake_case，写入日志/启动报告/IPC 错误）。
    pub fn as_str(self) -> &'static str {
        match self {
            DbFailureCode::DatabaseCorrupt => "database_corrupt",
            DbFailureCode::DatabaseTooNew => "database_too_new",
            DbFailureCode::DatabaseBusy => "database_busy",
            DbFailureCode::DatabaseIo => "database_io",
            DbFailureCode::Unknown => "unknown",
        }
    }

    /// 给用户看的简短中文原因（不含路径、SQL 或秘密）。
    pub fn user_reason(self) -> &'static str {
        match self {
            DbFailureCode::DatabaseCorrupt => "本地数据库疑似损坏，原文件已保留，未被覆盖",
            DbFailureCode::DatabaseTooNew => "数据库由更新版本创建，已阻止写入",
            DbFailureCode::DatabaseBusy => "数据库被占用，请稍后重试",
            DbFailureCode::DatabaseIo => "无法访问数据库文件，请检查数据目录权限",
            DbFailureCode::Unknown => "无法打开本地数据库",
        }
    }
}

impl std::fmt::Display for DbFailureCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 把打开/准备数据库时的 [`StorageError`] 归类为稳定的失败码。
pub fn classify_open_error(error: &StorageError) -> DbFailureCode {
    match error {
        StorageError::Corrupt(_) => DbFailureCode::DatabaseCorrupt,
        StorageError::DatabaseTooNew { .. } => DbFailureCode::DatabaseTooNew,
        StorageError::BusyTimeout => DbFailureCode::DatabaseBusy,
        StorageError::Io(_) => DbFailureCode::DatabaseIo,
        StorageError::Sqlite(reason) => classify_reason_text(reason),
        StorageError::MigrationFailed { .. }
        | StorageError::Validation(_)
        | StorageError::Conflict => DbFailureCode::Unknown,
    }
}

/// 对粗粒度 SQLite 原因文本做保守归类（不包含原始消息，仅内部判断）。
fn classify_reason_text(reason: &str) -> DbFailureCode {
    let lower = reason.to_ascii_lowercase();
    if lower.contains("corrupt")
        || lower.contains("notadatabase")
        || lower.contains("not a database")
        || lower.contains("malformed")
    {
        DbFailureCode::DatabaseCorrupt
    } else if lower.contains("busy") || lower.contains("locked") {
        DbFailureCode::DatabaseBusy
    } else if lower.contains("readonly")
        || lower.contains("read-only")
        || lower.contains("cannotopen")
        || lower.contains("cannot open")
        || lower.contains("disk")
        || lower.contains("ioerr")
        || lower.contains("permission")
        || lower.contains("not a directory")
    {
        DbFailureCode::DatabaseIo
    } else {
        DbFailureCode::Unknown
    }
}

/// 只读检查结果（序列化给前端 `DbInspection`）。
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DbInspection {
    pub exists: bool,
    pub size_bytes: Option<u64>,
    /// `"ok"` | `"corrupt"` | `"unreadable"` | `"missing"`。
    pub integrity: String,
    /// 稳定细节码，如 `database_corrupt` / `database_io` / `database_missing`。
    pub detail_code: Option<String>,
}

impl DbInspection {
    fn missing() -> Self {
        DbInspection {
            exists: false,
            size_bytes: None,
            integrity: "missing".to_string(),
            detail_code: Some("database_missing".to_string()),
        }
    }

    fn unreadable(detail: DbFailureCode) -> Self {
        DbInspection {
            exists: false,
            size_bytes: None,
            integrity: "unreadable".to_string(),
            detail_code: Some(detail.as_str().to_string()),
        }
    }
}

/// 只读检查数据库文件：`exists` / 大小 / `PRAGMA integrity_check` 结果。
///
/// **绝不修改或创建目标文件**（不建 WAL/SHM、不写任何字节）。WAL 模式数据库
/// 在缺少 `-shm` 时只读打开可能失败，此时返回 `"unreadable"`（前端会提示）；
/// 损坏/非数据库文件返回 `"corrupt"`；文件不存在返回 `"missing"`。
pub fn inspect_database(db_path: &Path) -> DbInspection {
    let metadata = match fs::metadata(db_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return DbInspection::missing();
        }
        Err(_) => {
            return DbInspection::unreadable(DbFailureCode::DatabaseIo);
        }
    };
    if !metadata.is_file() {
        return DbInspection::unreadable(DbFailureCode::DatabaseIo);
    }
    let size = metadata.len();
    let conn =
        match rusqlite::Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
            Ok(conn) => conn,
            Err(error) => {
                let mapped = StorageError::from_rusqlite(error);
                return inspection_failure(size, &mapped);
            }
        };
    let _ = conn.busy_timeout(std::time::Duration::from_millis(250));
    match crate::storage::database::integrity_check_connection(&conn) {
        Ok(()) => DbInspection {
            exists: true,
            size_bytes: Some(size),
            integrity: "ok".to_string(),
            detail_code: None,
        },
        Err(error) => inspection_failure(size, &error),
    }
}

fn inspection_failure(size: u64, error: &StorageError) -> DbInspection {
    let code = classify_open_error(error);
    if code == DbFailureCode::DatabaseCorrupt {
        DbInspection {
            exists: true,
            size_bytes: Some(size),
            integrity: "corrupt".to_string(),
            detail_code: Some(code.as_str().to_string()),
        }
    } else {
        DbInspection {
            exists: true,
            size_bytes: Some(size),
            integrity: "unreadable".to_string(),
            detail_code: Some(code.as_str().to_string()),
        }
    }
}

/// 一个本地备份的描述（序列化给前端 `BackupEntry`）。
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupEntry {
    pub name: String,
    pub size_bytes: u64,
    /// 备份创建时间（UTC ISO-8601）；优先从规范文件名解析，回退到 mtime。
    pub created_at: Option<String>,
}

/// 列出备份目录中所有名称合法（可由 [`backup_path`] 恢复）的普通 `.json`
/// 文件；按文件名倒序（时间戳命名下即最新在前）。不创建目录、不修改文件。
pub fn list_backups(backup_dir: &Path) -> Vec<BackupEntry> {
    let Ok(entries) = fs::read_dir(backup_dir) else {
        return Vec::new();
    };
    let mut backups = Vec::new();
    for entry in entries.flatten() {
        if !entry
            .file_type()
            .map(|kind| kind.is_file())
            .unwrap_or(false)
        {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if validate_backup_name(name).is_err() {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        let created_at =
            created_at_from_name(name).or_else(|| metadata.modified().ok().map(format_utc_iso));
        backups.push(BackupEntry {
            name: name.to_string(),
            size_bytes: metadata.len(),
            created_at,
        });
    }
    // 规范备份名为 `auronex-backup-YYYYMMDD-HHMMSS.json`，字典序倒序即最新在前。
    backups.sort_by(|a, b| b.name.cmp(&a.name));
    backups
}

/// 严格校验备份名并返回 `backup_dir/name`；不访问文件系统。
///
/// 约束：非空、≤64 字符、仅 `[A-Za-z0-9._-]`、以 `.json` 结尾且前缀非空、
/// 无路径分隔符、无 `..`。任何不满足者返回
/// `RecoveryError::Validation("backup_invalid_name")`。
pub fn backup_path(backup_dir: &Path, name: &str) -> Result<PathBuf, RecoveryError> {
    validate_backup_name(name)?;
    Ok(backup_dir.join(name))
}

fn validate_backup_name(name: &str) -> Result<(), RecoveryError> {
    if name.is_empty() || name.chars().count() > MAX_BACKUP_NAME_LEN {
        return Err(RecoveryError::Validation("backup_invalid_name"));
    }
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(RecoveryError::Validation("backup_invalid_name"));
    }
    if !name.ends_with(BACKUP_FILE_SUFFIX) || name.len() <= BACKUP_FILE_SUFFIX.len() {
        return Err(RecoveryError::Validation("backup_invalid_name"));
    }
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err(RecoveryError::Validation("backup_invalid_name"));
    }
    Ok(())
}

/// 校验备份名并读取备份内容（有界读取，超过 `MAX_BACKUP_BYTES` 拒绝）。
fn read_backup_bytes(backup_file: &Path) -> Result<Vec<u8>, RecoveryError> {
    let metadata = match fs::metadata(backup_file) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(RecoveryError::Io("backup_not_found"));
        }
        Err(_) => return Err(RecoveryError::Io("backup_unreadable")),
    };
    if !metadata.is_file() {
        return Err(RecoveryError::Io("backup_not_found"));
    }
    if metadata.len() > MAX_BACKUP_BYTES as u64 {
        return Err(RecoveryError::Validation("backup_too_large"));
    }
    let file = File::open(backup_file).map_err(|_| RecoveryError::Io("backup_unreadable"))?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_BACKUP_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| RecoveryError::Io("backup_unreadable"))?;
    if bytes.len() > MAX_BACKUP_BYTES {
        return Err(RecoveryError::Validation("backup_too_large"));
    }
    Ok(bytes)
}

/// 创建备份：导出主机白名单字段 → 原子写入备份目录 → 只保留最新 10 个
/// 自动备份（`auronex-backup-*.json`；不删除其它文件）。
pub fn create_backup(
    db: &Database,
    backup_dir: &Path,
    now: SystemTime,
) -> Result<BackupEntry, RecoveryError> {
    fs::create_dir_all(backup_dir).map_err(|_| RecoveryError::Io("backup_write_failed"))?;
    let name = backup_file_name(now);
    let mut bytes = Vec::new();
    backup::export_backup(db, &mut bytes)
        .map_err(|_| RecoveryError::Backup("backup_export_failed"))?;
    write_private_atomic(&backup_dir.join(&name), &bytes)
        .map_err(|_| RecoveryError::Io("backup_write_failed"))?;
    let entry = BackupEntry {
        name,
        size_bytes: bytes.len() as u64,
        created_at: Some(format_utc_iso(now)),
    };
    prune_auto_backups(backup_dir);
    Ok(entry)
}

/// 从备份恢复（数据库可用时）：校验名称与大小 → 事务恢复（失败回滚，原行
/// 保持不动）。不修改/保留数据库文件本身。
pub fn restore_backup_from_dir(
    db: &Database,
    backup_dir: &Path,
    name: &str,
) -> Result<RestoreOutcome, RecoveryError> {
    // 恢复前检查当前数据库完整性（PRD §11：完整性检查在备份/恢复/迁移期间执行）。
    // 数据库可打开但数据页损坏时，此处拒绝事务恢复；命令层会切换到保留原文件
    // 的文件级恢复路径（restore_recovery_database）。
    db.integrity_check()
        .map_err(|_| RecoveryError::Backup("database_integrity_failed"))?;
    let backup_file = backup_path(backup_dir, name)?;
    let bytes = read_backup_bytes(&backup_file)?;
    let restored =
        backup::restore_backup(db, &mut Cursor::new(&bytes)).map_err(map_restore_error)?;
    Ok(RestoreOutcome {
        restored_hosts: restored,
        preserved_original: None,
    })
}

/// 恢复模式下的完整文件级恢复（数据库当前不可用/占位库时使用）：
///
/// 1. 校验备份名、大小并在内存占位库上完整校验备份内容（此步失败不触碰原文件）；
/// 2. 在目标目录创建临时库，迁移 → 恢复 → `integrity_check` → 切回 DELETE
///    日志模式（确保主文件自包含，关闭后无未 checkpoint 的 WAL）；
/// 3. 把原数据库及 `-wal`/`-shm` 重命名为 `<db>.pre-restore-<UTC>` 副本（不删除）；
/// 4. 原子 rename 临时库到 `<db>`，再 `db.reopen_at(<db>)` 把句柄切到真实文件；
/// 5. 任一步失败尽力回滚原文件并返回短错误。
pub fn restore_recovery_database(
    db: &Database,
    db_path: &Path,
    backup_dir: &Path,
    name: &str,
    now: SystemTime,
) -> Result<RestoreOutcome, RecoveryError> {
    let backup_file = backup_path(backup_dir, name)?;
    let bytes = read_backup_bytes(&backup_file)?;

    // 先在内存占位库上完整校验备份（schema/字段/事务）；失败时不触碰原文件。
    let validation_db =
        Database::open_placeholder().map_err(|_| RecoveryError::Io("restore_prepare_failed"))?;
    let validated_hosts = backup::restore_backup(&validation_db, &mut Cursor::new(&bytes))
        .map_err(map_restore_error)?;
    drop(validation_db);

    // 在目标目录准备已恢复且自包含的临时数据库。
    let parent = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|_| RecoveryError::Io("restore_prepare_failed"))?;
    let temp_path = temp_db_path(db_path);
    let restored_hosts = match prepare_restored_database(&temp_path, &bytes) {
        Ok(restored) => restored,
        Err(error) => {
            cleanup_temp_db(&temp_path);
            return Err(error);
        }
    };
    if restored_hosts != validated_hosts {
        cleanup_temp_db(&temp_path);
        return Err(RecoveryError::Backup("restore_failed"));
    }

    // 保留原数据库及 sidecar（重命名，不删除）。
    let mut preserved: Option<PathBuf> = None;
    let mut moved_sidecars: Vec<(PathBuf, PathBuf)> = Vec::new();
    let original_present = fs::symlink_metadata(db_path).is_ok();
    if original_present {
        let preserved_path = preserved_db_path(db_path, now);
        if fs::rename(db_path, &preserved_path).is_err() {
            cleanup_temp_db(&temp_path);
            return Err(RecoveryError::Io("restore_preserve_failed"));
        }
        preserved = Some(preserved_path);
        for suffix in ["-wal", "-shm", "-journal"] {
            let sidecar = append_suffix(db_path, suffix);
            if fs::symlink_metadata(&sidecar).is_ok() {
                let target = append_suffix(preserved.as_ref().expect("preserved set"), suffix);
                if fs::rename(&sidecar, &target).is_err() {
                    rollback_original(db_path, preserved.as_deref(), &moved_sidecars, false);
                    cleanup_temp_db(&temp_path);
                    return Err(RecoveryError::Io("restore_preserve_failed"));
                }
                moved_sidecars.push((sidecar, target));
            }
        }
    }

    // 原子切换到新库（同一目录内 rename）。
    if fs::rename(&temp_path, db_path).is_err() {
        rollback_original(db_path, preserved.as_deref(), &moved_sidecars, false);
        cleanup_temp_db(&temp_path);
        return Err(RecoveryError::Io("restore_switch_failed"));
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(append_suffix(&temp_path, suffix));
    }

    // 把占位句柄切到真实文件；失败则回滚原文件。
    if db.reopen_at(db_path).is_err() {
        rollback_original(db_path, preserved.as_deref(), &moved_sidecars, true);
        return Err(RecoveryError::Io("restore_switch_failed"));
    }

    let preserved_original = preserved
        .as_ref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().to_string());
    Ok(RestoreOutcome {
        restored_hosts,
        preserved_original,
    })
}

/// 删除本地数据的结果：已删除项（固定顺序中文标签）+ 是否存在未完成项。
///
/// 删除采用"尽力而为、逐类继续"策略并**最后才删除数据库主文件**：
/// - 日志/备份/传输记录任一删除失败时继续处理其它项，并在 `incomplete`
///   中如实标记；不会把"部分删除"谎报为全部成功。
/// - 数据库侧车（`-shm`/`-wal`/`-journal`）先删；任一侧车删除失败则跳过
///   主库删除，保留主机/分组数据，避免"主库已删但侧车残留"造成误报。
/// - 只有 `db.reopen_placeholder()`（释放文件句柄）失败才返回 `Err`，
///   此时尚未删除任何文件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteReport {
    /// 实际删除成功的类别标签，顺序固定为：数据库、日志、备份、未完成传输记录。
    pub deleted: Vec<String>,
    /// 至少有一类未能删除（具体原因不携带路径；调用方显示"部分删除"）。
    pub incomplete: bool,
}

/// 删除本应用本地数据（RT-11-23）：
///
/// - 先 `db.reopen_placeholder()` 释放数据库文件句柄；
/// - 删除 `logs/auronex.log*`、`backups/*.json`、`sftp-inflight.json`，
///   **最后**删除 `auronex.sqlite`（先删 `-shm`/`-wal`/`-journal`）；
/// - 保留 `runtime.marker`、私钥、SSH config、远端数据、其它文件与 OS 凭据；
/// - 返回 [`DeleteReport`]；单个类别失败不中断其它类别，由 `incomplete` 标记。
pub fn delete_app_data(db: &Database, data_dir: &Path) -> Result<DeleteReport, RecoveryError> {
    // 先释放文件句柄（Windows 上删除打开中的文件会失败）。
    db.reopen_placeholder()
        .map_err(|_| RecoveryError::Io("delete_prepare_failed"))?;

    let mut incomplete = false;

    // 1) 本地日志：仅 logs/auronex.log*（普通文件）。
    // 目录不存在视为无日志；目录不可读（权限等）视为部分失败，不能静默当作成功。
    let mut removed_logs = false;
    match fs::read_dir(data_dir.join("logs")) {
        Ok(entries) => {
            for entry in entries {
                let Ok(entry) = entry else {
                    incomplete = true;
                    continue;
                };
                let file_name = entry.file_name();
                let Some(name) = file_name.to_str() else {
                    continue;
                };
                if !(name == LOG_FILE_NAME || name.starts_with("auronex.log.")) {
                    continue;
                }
                if !entry
                    .file_type()
                    .map(|kind| kind.is_file())
                    .unwrap_or(false)
                {
                    continue;
                }
                match remove_if_exists(&entry.path()) {
                    Ok(true) => removed_logs = true,
                    Ok(false) => {}
                    Err(_) => incomplete = true,
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => incomplete = true,
    }

    // 2) 备份：仅 backups/*.json（普通文件）。
    let mut removed_backups = false;
    match fs::read_dir(data_dir.join("backups")) {
        Ok(entries) => {
            for entry in entries {
                let Ok(entry) = entry else {
                    incomplete = true;
                    continue;
                };
                let file_name = entry.file_name();
                let Some(name) = file_name.to_str() else {
                    continue;
                };
                if !name.ends_with(".json") {
                    continue;
                }
                if !entry
                    .file_type()
                    .map(|kind| kind.is_file())
                    .unwrap_or(false)
                {
                    continue;
                }
                match remove_if_exists(&entry.path()) {
                    Ok(true) => removed_backups = true,
                    Ok(false) => {}
                    Err(_) => incomplete = true,
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => incomplete = true,
    }

    // 3) 未完成 SFTP 传输记录。
    let mut removed_journal = false;
    match remove_if_exists(&data_dir.join(INFLIGHT_FILE_NAME)) {
        Ok(true) => removed_journal = true,
        Ok(false) => {}
        Err(_) => incomplete = true,
    }

    // 4) 本地数据库最后删除：先侧车、后主库；侧车失败则保留主库（数据不丢）。
    let mut removed_db = false;
    let mut sidecars_ok = true;
    for suffix in ["-shm", "-wal", "-journal"] {
        match remove_if_exists(&append_suffix(&data_dir.join(DB_FILE_NAME), suffix)) {
            Ok(_) => {}
            Err(_) => {
                // 任一侧车删除失败即停止后续侧车删除并保留主库：避免"删掉 WAL
                // 却保留主库"造成主库与侧车不一致（数据可能丢失）。
                sidecars_ok = false;
                incomplete = true;
                break;
            }
        }
    }
    if sidecars_ok {
        match remove_if_exists(&data_dir.join(DB_FILE_NAME)) {
            Ok(true) => removed_db = true,
            Ok(false) => {}
            Err(_) => incomplete = true,
        }
    }

    // 固定顺序输出，与前端保留/删除预览及文档一致。
    let mut deleted = Vec::new();
    if removed_db {
        deleted.push("本地数据库（主机与分组）".to_string());
    }
    if removed_logs {
        deleted.push("本地日志".to_string());
    }
    if removed_backups {
        deleted.push("备份文件".to_string());
    }
    if removed_journal {
        deleted.push("未完成传输记录".to_string());
    }
    Ok(DeleteReport {
        deleted,
        incomplete,
    })
}

impl RecoveryError {
    /// 稳定短错误码（不含路径/秘密）。
    pub fn code(&self) -> &'static str {
        match self {
            RecoveryError::Validation(code)
            | RecoveryError::Io(code)
            | RecoveryError::Backup(code) => code,
        }
    }

    /// 简短中文原因（不含路径/秘密）。
    pub fn message(&self) -> &'static str {
        match self.code() {
            "backup_invalid_name" => "备份名称无效",
            "backup_too_large" => "备份文件过大，已拒绝",
            "backup_not_found" => "备份文件不存在",
            "backup_unreadable" => "无法读取备份文件",
            "backup_read_failed" => "读取备份文件失败",
            "backup_invalid" => "备份文件内容无效，未恢复任何数据",
            "backup_export_failed" => "无法导出备份数据",
            "backup_write_failed" => "无法创建备份文件",
            "backup_restore_failed" => "从备份恢复失败，原数据未改动",
            "restore_prepare_failed" => "无法准备恢复环境，原数据库未改动",
            "restore_integrity_failed" => "恢复后的数据库完整性检查失败，原数据库未改动",
            "restore_preserve_failed" => "无法保留原数据库文件，恢复已取消",
            "restore_switch_failed" => "切换数据库文件失败，已保留原文件",
            "restore_failed" => "从备份恢复失败，原数据库未改动",
            "database_integrity_failed" => "数据库完整性检查未通过，操作已取消（原文件保留）",
            "delete_prepare_failed" => "无法释放数据库文件，删除未执行",
            "delete_failed" => "删除本地数据失败",
            _ => "本地数据操作失败",
        }
    }
}

impl std::fmt::Display for RecoveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for RecoveryError {}

/// 恢复/删除结果（序列化给前端 `RestoreOutcome`）。
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    pub restored_hosts: usize,
    /// 恢复模式：保留的原数据库副本文件名（如
    /// `auronex.sqlite.pre-restore-20261223-030405`）；可用库内事务恢复时
    /// 为 `None`。
    pub preserved_original: Option<String>,
}

/// 恢复/备份/删除类错误的粗粒度分类（无路径、无秘密）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryError {
    Validation(&'static str),
    Io(&'static str),
    Backup(&'static str),
}

/// 把备份恢复过程中的存储错误映射为恢复错误。
fn map_restore_error(error: StorageError) -> RecoveryError {
    match error {
        StorageError::Validation(field) if field == "backup_size" => {
            RecoveryError::Validation("backup_too_large")
        }
        StorageError::Validation(_) => RecoveryError::Backup("backup_invalid"),
        StorageError::Io(_) => RecoveryError::Io("backup_read_failed"),
        _ => RecoveryError::Backup("backup_invalid"),
    }
}

/// 生成备份文件名：`auronex-backup-YYYYMMDD-HHMMSS.json`（UTC）。
fn backup_file_name(now: SystemTime) -> String {
    let iso = format_utc_iso(now);
    let digits: String = iso.chars().filter(|ch| ch.is_ascii_digit()).collect();
    if digits.len() == 14 {
        format!(
            "{}{}-{}{}",
            BACKUP_FILE_PREFIX,
            &digits[0..8],
            &digits[8..14],
            BACKUP_FILE_SUFFIX
        )
    } else {
        // 理论上不会发生（正常年份下 format_utc_iso 固定 14 位数字）。
        format!("{BACKUP_FILE_PREFIX}{digits}{BACKUP_FILE_SUFFIX}")
    }
}

/// `YYYYMMDD-HHMMSS` 形式的时间戳（用于 pre-restore 副本名）。
fn compact_timestamp(now: SystemTime) -> String {
    let iso = format_utc_iso(now);
    let digits: String = iso.chars().filter(|ch| ch.is_ascii_digit()).collect();
    if digits.len() == 14 {
        format!("{}-{}", &digits[0..8], &digits[8..14])
    } else {
        digits
    }
}

/// 从规范备份文件名还原 `createdAt`（UTC ISO-8601）；非规范名返回 `None`。
fn created_at_from_name(name: &str) -> Option<String> {
    let rest = name
        .strip_prefix(BACKUP_FILE_PREFIX)?
        .strip_suffix(BACKUP_FILE_SUFFIX)?;
    let (date, time) = rest.split_once('-')?;
    if date.len() != 8
        || time.len() != 6
        || !date.bytes().all(|byte| byte.is_ascii_digit())
        || !time.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let month: u32 = date[4..6].parse().ok()?;
    let day: u32 = date[6..8].parse().ok()?;
    let hour: u32 = time[0..2].parse().ok()?;
    let minute: u32 = time[2..4].parse().ok()?;
    let second: u32 = time[4..6].parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    Some(format!(
        "{}-{}-{}T{}:{}:{}Z",
        &date[0..4],
        &date[4..6],
        &date[6..8],
        &time[0..2],
        &time[2..4],
        &time[4..6]
    ))
}

/// 创建备份后裁剪自动备份，只保留最新 `CANDIDATE_MAX_BACKUPS` 个。
fn prune_auto_backups(backup_dir: &Path) {
    let auto_backups: Vec<BackupEntry> = list_backups(backup_dir)
        .into_iter()
        .filter(|entry| entry.name.starts_with(BACKUP_FILE_PREFIX))
        .collect();
    for entry in auto_backups.into_iter().skip(CANDIDATE_MAX_BACKUPS) {
        let _ = fs::remove_file(backup_dir.join(&entry.name));
    }
}

/// 原子写入私有文件（临时文件 0600 → sync → rename；失败清理临时文件）。
fn write_private_atomic(target: &Path, bytes: &[u8]) -> Result<(), ()> {
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = target.file_name().ok_or(())?;
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(
        ".{}.tmp-{}-{}",
        file_name.to_string_lossy(),
        std::process::id(),
        unique
    ));
    let result = (|| -> Result<(), ()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp).map_err(|_| ())?;
        file.write_all(bytes).map_err(|_| ())?;
        file.sync_all().map_err(|_| ())?;
        drop(file);
        fs::rename(&temp, target).map_err(|_| ())?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// 在临时路径创建并准备已恢复的数据库，返回恢复的主机行数。
///
/// 完成后切换为 DELETE 日志模式并关闭，保证临时文件是自包含的，可直接
/// rename 到目标位置。
fn prepare_restored_database(temp_path: &Path, bytes: &[u8]) -> Result<usize, RecoveryError> {
    let temp_db =
        Database::open(temp_path).map_err(|_| RecoveryError::Io("restore_prepare_failed"))?;
    let restored =
        backup::restore_backup(&temp_db, &mut Cursor::new(bytes)).map_err(map_restore_error)?;
    temp_db
        .integrity_check()
        .map_err(|_| RecoveryError::Backup("restore_integrity_failed"))?;
    {
        let conn = temp_db.conn();
        // WAL → 先 checkpoint 再切回 DELETE，确保数据全部落到主文件。
        let busy: i64 = conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .map_err(|_| RecoveryError::Io("restore_prepare_failed"))?;
        if busy != 0 {
            return Err(RecoveryError::Io("restore_prepare_failed"));
        }
        conn.pragma_update(None, "journal_mode", "DELETE")
            .map_err(|_| RecoveryError::Io("restore_prepare_failed"))?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(|_| RecoveryError::Io("restore_prepare_failed"))?;
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(RecoveryError::Io("restore_prepare_failed"));
        }
    }
    drop(temp_db);
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(append_suffix(temp_path, suffix));
    }
    Ok(restored)
}

/// 生成 `<db>.pre-restore-<UTC>` 路径；若已存在则追加 `-<n>` 避免覆盖旧副本。
fn preserved_db_path(db_path: &Path, now: SystemTime) -> PathBuf {
    let stamp = compact_timestamp(now);
    let mut candidate = append_suffix(db_path, &format!(".pre-restore-{stamp}"));
    let mut suffix = 1u32;
    while fs::symlink_metadata(&candidate).is_ok() && suffix <= 100 {
        candidate = append_suffix(db_path, &format!(".pre-restore-{stamp}-{suffix}"));
        suffix += 1;
    }
    candidate
}

/// 临时库路径：与目标数据库同目录（保证 rename 原子性），隐藏文件名。
fn temp_db_path(db_path: &Path) -> PathBuf {
    let parent = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = db_path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| DB_FILE_NAME.to_string());
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{}.restore-{}-{}.tmp",
        name,
        std::process::id(),
        unique
    ))
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn cleanup_temp_db(temp_path: &Path) {
    let _ = fs::remove_file(temp_path);
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(append_suffix(temp_path, suffix));
    }
}

/// 尽力回滚：移除新库（若已装入），恢复原数据库与 `-wal`/`-shm`。
fn rollback_original(
    db_path: &Path,
    preserved: Option<&Path>,
    moved_sidecars: &[(PathBuf, PathBuf)],
    new_installed: bool,
) {
    if new_installed {
        let _ = fs::remove_file(db_path);
        for suffix in ["-wal", "-shm", "-journal"] {
            let _ = fs::remove_file(append_suffix(db_path, suffix));
        }
    }
    for (original, preserved_sidecar) in moved_sidecars.iter().rev() {
        if fs::symlink_metadata(preserved_sidecar).is_ok() {
            let _ = fs::rename(preserved_sidecar, original);
        }
    }
    if let Some(preserved) = preserved {
        if fs::symlink_metadata(preserved).is_ok() {
            let _ = fs::rename(preserved, db_path);
        }
    }
}

/// 删除文件；不存在返回 `Ok(false)`，其它删除错误返回 `delete_failed`。
fn remove_if_exists(path: &Path) -> Result<bool, RecoveryError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(RecoveryError::Io("delete_failed")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::repositories::HostRepository;
    use crate::storage::Host;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, UNIX_EPOCH};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let unique = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-recovery-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn at(seconds: i64) -> SystemTime {
        if seconds >= 0 {
            UNIX_EPOCH + Duration::from_secs(seconds as u64)
        } else {
            UNIX_EPOCH - Duration::from_secs(seconds.unsigned_abs())
        }
    }

    fn host(id: &str, name: &str, updated_at: i64) -> Host {
        Host {
            id: id.to_string(),
            name: name.to_string(),
            group_id: None,
            address: "10.0.0.1".to_string(),
            port: 22,
            username: "ops".to_string(),
            tags_json: "[]".to_string(),
            credential_ref: None,
            favorite: false,
            last_connected_at: None,
            updated_at,
        }
    }

    fn ids(db: &Database) -> Vec<String> {
        let mut ids: Vec<String> = HostRepository::new(db)
            .list()
            .expect("list hosts")
            .into_iter()
            .map(|host| host.id)
            .collect();
        ids.sort();
        ids
    }

    fn backup_dir_in(dir: &Path) -> PathBuf {
        dir.join("backups")
    }

    // ---------- 失败码与检查 ----------

    #[test]
    fn failure_codes_have_stable_strings_and_safe_reasons() {
        assert_eq!(DbFailureCode::DatabaseCorrupt.as_str(), "database_corrupt");
        assert_eq!(DbFailureCode::DatabaseTooNew.as_str(), "database_too_new");
        assert_eq!(DbFailureCode::DatabaseBusy.as_str(), "database_busy");
        assert_eq!(DbFailureCode::DatabaseIo.as_str(), "database_io");
        assert_eq!(DbFailureCode::Unknown.as_str(), "unknown");
        for code in [
            DbFailureCode::DatabaseCorrupt,
            DbFailureCode::DatabaseTooNew,
            DbFailureCode::DatabaseBusy,
            DbFailureCode::DatabaseIo,
            DbFailureCode::Unknown,
        ] {
            let reason = code.user_reason();
            assert!(!reason.is_empty());
            assert!(!reason.contains('/'));
            assert!(!reason.contains('\\'));
            assert!(!reason.contains("password"));
            assert!(!reason.contains("secret"));
        }
    }

    #[test]
    fn classify_open_error_covers_all_variants() {
        assert_eq!(
            classify_open_error(&StorageError::Corrupt("x".to_string())),
            DbFailureCode::DatabaseCorrupt
        );
        assert_eq!(
            classify_open_error(&StorageError::DatabaseTooNew {
                current: 9,
                max_supported: 1
            }),
            DbFailureCode::DatabaseTooNew
        );
        assert_eq!(
            classify_open_error(&StorageError::BusyTimeout),
            DbFailureCode::DatabaseBusy
        );
        assert_eq!(
            classify_open_error(&StorageError::Io("x".to_string())),
            DbFailureCode::DatabaseIo
        );
        for reason in [
            "sqlite error code DatabaseCorrupt",
            "sqlite error code NotADatabase",
            "database disk image is malformed",
        ] {
            assert_eq!(
                classify_open_error(&StorageError::Sqlite(reason.to_string())),
                DbFailureCode::DatabaseCorrupt,
                "reason: {reason}"
            );
        }
        assert_eq!(
            classify_open_error(&StorageError::Sqlite(
                "sqlite error code DatabaseBusy".to_string()
            )),
            DbFailureCode::DatabaseBusy
        );
        for reason in [
            "sqlite error code DatabaseReadOnly",
            "sqlite error code CannotOpen",
            "sqlite error code DiskFull",
        ] {
            assert_eq!(
                classify_open_error(&StorageError::Sqlite(reason.to_string())),
                DbFailureCode::DatabaseIo,
                "reason: {reason}"
            );
        }
        assert_eq!(
            classify_open_error(&StorageError::Sqlite("something else".to_string())),
            DbFailureCode::Unknown
        );
        assert_eq!(
            classify_open_error(&StorageError::MigrationFailed {
                version: 2,
                reason: "x".to_string()
            }),
            DbFailureCode::Unknown
        );
        assert_eq!(
            classify_open_error(&StorageError::Conflict),
            DbFailureCode::Unknown
        );
    }

    #[test]
    fn inspect_missing_database_reports_missing_and_creates_nothing() {
        let dir = temp_dir("inspect-missing");
        let db_path = dir.join(DB_FILE_NAME);
        let before: Vec<_> = fs::read_dir(&dir).expect("dir").flatten().collect();
        let report = inspect_database(&db_path);
        assert!(!report.exists);
        assert_eq!(report.size_bytes, None);
        assert_eq!(report.integrity, "missing");
        assert_eq!(report.detail_code.as_deref(), Some("database_missing"));
        assert!(!db_path.exists(), "inspect must not create the file");
        let after: Vec<_> = fs::read_dir(&dir).expect("dir").flatten().collect();
        assert_eq!(
            before.len(),
            after.len(),
            "inspect must not create sidecars"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_corrupt_database_reports_corrupt_and_preserves_bytes() {
        let dir = temp_dir("inspect-corrupt");
        let db_path = dir.join(DB_FILE_NAME);
        let garbage: Vec<u8> = (0..600u32)
            .map(|index| (index.wrapping_mul(53) % 239) as u8)
            .collect();
        fs::write(&db_path, &garbage).expect("write garbage");
        let report = inspect_database(&db_path);
        assert!(report.exists);
        assert_eq!(report.size_bytes, Some(garbage.len() as u64));
        assert_eq!(report.integrity, "corrupt", "report: {report:?}");
        assert_eq!(report.detail_code.as_deref(), Some("database_corrupt"));
        assert_eq!(
            fs::read(&db_path).expect("read back"),
            garbage,
            "inspect must never modify the corrupt file"
        );
        let names: Vec<String> = fs::read_dir(&dir)
            .expect("dir")
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        assert_eq!(names, vec![DB_FILE_NAME.to_string()], "no sidecars created");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_valid_database_reports_ok_without_modifying_bytes() {
        let dir = temp_dir("inspect-ok");
        let db_path = dir.join("plain.sqlite");
        // 使用普通日志模式（DELETE）创建，只读打开可成功检查。
        {
            let conn = rusqlite::Connection::open(&db_path).expect("plain db");
            conn.execute_batch(
                "CREATE TABLE t (id INTEGER PRIMARY KEY, payload TEXT);
                 INSERT INTO t (id, payload) VALUES (1, 'hello');",
            )
            .expect("seed plain db");
        }
        let before = fs::read(&db_path).expect("bytes before");
        let report = inspect_database(&db_path);
        assert!(report.exists);
        assert_eq!(report.size_bytes, Some(before.len() as u64));
        assert_eq!(report.integrity, "ok", "report: {report:?}");
        assert_eq!(report.detail_code, None);
        assert_eq!(fs::read(&db_path).expect("bytes after"), before);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_app_wal_database_never_reports_corrupt_and_keeps_bytes() {
        let dir = temp_dir("inspect-wal");
        let db_path = dir.join(DB_FILE_NAME);
        {
            let db = Database::open(&db_path).expect("open app db");
            HostRepository::new(&db)
                .insert(&host("h-1", "box", 1))
                .expect("insert");
            db.integrity_check().expect("healthy");
        }
        let before = fs::read(&db_path).expect("bytes before");
        let report = inspect_database(&db_path);
        assert!(report.exists);
        assert_eq!(report.size_bytes, Some(before.len() as u64));
        // WAL 库在缺少 -shm 时只读打开可能失败：ok 或 unreadable 都可接受，
        // 但绝不能被误报为 corrupt，且主文件字节不得改变。
        assert!(
            report.integrity == "ok" || report.integrity == "unreadable",
            "report: {report:?}"
        );
        assert_eq!(fs::read(&db_path).expect("bytes after"), before);
        let _ = fs::remove_dir_all(&dir);
    }

    // ---------- 备份名校验 ----------

    #[test]
    fn backup_path_accepts_only_safe_json_names() {
        let dir = Path::new("/tmp/auronex-backups");
        for name in [
            "auronex-backup-20261223-030405.json",
            "manual_1-2.json",
            "a.json",
        ] {
            let path = backup_path(dir, name).expect("valid name");
            assert_eq!(path, dir.join(name));
        }
        let long = format!("{}.json", "a".repeat(60));
        assert!(long.len() > 64);
        for bad in [
            "",
            ".",
            "..",
            ".json",
            "x.txt",
            "x.json.bak",
            "../evil.json",
            "a/b.json",
            "a\\b.json",
            "..json",
            "a..b.json",
            "x.json/../../evil.json",
            "name with space.json",
            "name:colon.json",
            "nul\0.json",
            long.as_str(),
        ] {
            let error = backup_path(dir, bad).expect_err("unsafe name must be rejected");
            assert_eq!(error.code(), "backup_invalid_name", "name: {bad:?}");
            assert!(matches!(error, RecoveryError::Validation(_)));
            assert!(!error.message().contains('/'));
        }
    }

    // ---------- 备份创建/列表/恢复 ----------

    #[test]
    fn create_backup_list_and_restore_roundtrip() {
        let dir = temp_dir("backup-roundtrip");
        let backup_dir = backup_dir_in(&dir);
        let db = Database::open_in_memory().expect("db");
        let repo = HostRepository::new(&db);
        repo.insert(&host("h-a", "alpha", 10)).expect("insert a");
        repo.insert(&host("h-b", "beta", 11)).expect("insert b");

        let now = at(1_797_995_045); // 2026-12-23T03:04:05Z
        let entry = create_backup(&db, &backup_dir, now).expect("create backup");
        assert_eq!(entry.name, "auronex-backup-20261223-030405.json");
        assert_eq!(entry.created_at.as_deref(), Some("2026-12-23T03:04:05Z"));
        let backup_file = backup_dir.join(&entry.name);
        assert!(backup_file.is_file());
        assert_eq!(
            entry.size_bytes,
            fs::metadata(&backup_file).expect("metadata").len()
        );
        let raw = fs::read_to_string(&backup_file).expect("backup json");
        assert!(raw.contains("alpha") && raw.contains("beta"));
        for forbidden in ["password", "passphrase", "PRIVATE KEY", "secret"] {
            assert!(
                !raw.to_lowercase().contains(&forbidden.to_lowercase()),
                "backup must not contain {forbidden}"
            );
        }

        let listed = list_backups(&backup_dir);
        assert_eq!(listed, vec![entry.clone()]);

        // 修改当前数据：删除 h-a、新增 h-c。
        repo.delete("h-a").expect("delete a");
        repo.insert(&host("h-c", "gamma", 12)).expect("insert c");
        assert_eq!(ids(&db), vec!["h-b", "h-c"]);

        let outcome =
            restore_backup_from_dir(&db, &backup_dir, &entry.name).expect("restore backup");
        assert_eq!(outcome.restored_hosts, 2);
        assert_eq!(
            outcome.preserved_original, None,
            "available DB path uses transaction"
        );
        assert_eq!(ids(&db), vec!["h-a", "h-b"]);

        // 再次修改后可从同一备份再次恢复（幂等往返）。
        repo.delete("h-a").expect("delete a again");
        let outcome =
            restore_backup_from_dir(&db, &backup_dir, &entry.name).expect("restore again");
        assert_eq!(outcome.restored_hosts, 2);
        assert_eq!(ids(&db), vec!["h-a", "h-b"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_backup_retains_only_latest_ten_auto_backups() {
        let dir = temp_dir("backup-retention");
        let backup_dir = backup_dir_in(&dir);
        let db = Database::open_in_memory().expect("db");
        HostRepository::new(&db)
            .insert(&host("h-1", "box", 1))
            .expect("insert");
        let base = 1_797_995_045i64;
        let mut created = Vec::new();
        for offset in 0..12i64 {
            let entry = create_backup(&db, &backup_dir, at(base + offset)).expect("backup");
            created.push(entry.name);
        }
        let listed = list_backups(&backup_dir);
        assert_eq!(listed.len(), CANDIDATE_MAX_BACKUPS);
        assert_eq!(listed[0].name, created[11], "newest first");
        assert!(listed.iter().any(|entry| entry.name == created[2]));
        assert!(!listed.iter().any(|entry| entry.name == created[0]));
        assert!(!listed.iter().any(|entry| entry.name == created[1]));
        assert!(
            !backup_dir.join(&created[0]).exists(),
            "oldest backup pruned"
        );
        assert!(
            !backup_dir.join(&created[1]).exists(),
            "second oldest pruned"
        );
        assert!(backup_dir.join(&created[2]).exists(), "tenth newest kept");
        assert!(backup_dir.join(&created[11]).exists(), "newest kept");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_backup_does_not_prune_foreign_files() {
        let dir = temp_dir("backup-foreign");
        let backup_dir = backup_dir_in(&dir);
        fs::create_dir_all(&backup_dir).expect("backup dir");
        fs::write(backup_dir.join("keep.txt"), b"keep").expect("keep.txt");
        fs::write(backup_dir.join("notes.json"), b"{}").expect("notes.json");
        let db = Database::open_in_memory().expect("db");
        for offset in 0..12i64 {
            create_backup(&db, &backup_dir, at(1_797_995_045 + offset)).expect("backup");
        }
        assert!(backup_dir.join("keep.txt").is_file());
        assert!(backup_dir.join("notes.json").is_file());
        let listed = list_backups(&backup_dir);
        // 10 个自动备份 + notes.json（合法 .json 名，非自动备份不参与裁剪）。
        assert_eq!(listed.len(), CANDIDATE_MAX_BACKUPS + 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_backup_rejects_invalid_or_missing_content_and_keeps_rows() {
        let dir = temp_dir("backup-invalid");
        let backup_dir = backup_dir_in(&dir);
        fs::create_dir_all(&backup_dir).expect("backup dir");
        let db = Database::open_in_memory().expect("db");
        let repo = HostRepository::new(&db);
        repo.insert(&host("h-keep", "keep", 1)).expect("insert");

        for (name, content) in [
            ("bad.json", "not json at all"),
            ("schema.json", r#"{"schema_version": 99, "hosts": []}"#),
            (
                "hosts_bad.json",
                r#"{"schema_version": 1, "hosts": [{"id": "", "name": "", "group_id": null, "address": "", "port": 22, "username": "", "tags": "[]", "credential_ref": null, "updated_at": 1}]}"#,
            ),
        ] {
            fs::write(backup_dir.join(name), content).expect("write bad backup");
            let error = restore_backup_from_dir(&db, &backup_dir, name)
                .expect_err("invalid backup must be rejected");
            assert_eq!(error.code(), "backup_invalid", "name {name}: {error:?}");
            assert_eq!(ids(&db), vec!["h-keep"], "rows untouched after {name}");
        }

        let error = restore_backup_from_dir(&db, &backup_dir, "missing.json")
            .expect_err("missing backup must be rejected");
        assert_eq!(error.code(), "backup_not_found");
        assert_eq!(ids(&db), vec!["h-keep"]);

        let error = restore_backup_from_dir(&db, &backup_dir, "../evil.json")
            .expect_err("traversal name rejected before fs access");
        assert_eq!(error.code(), "backup_invalid_name");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_rejects_oversized_backup_without_touching_rows() {
        let dir = temp_dir("backup-oversize");
        let backup_dir = backup_dir_in(&dir);
        fs::create_dir_all(&backup_dir).expect("backup dir");
        let name = "auronex-backup-huge.json";
        let file = File::create(backup_dir.join(name)).expect("create sparse file");
        file.set_len(MAX_BACKUP_BYTES as u64 + 1)
            .expect("set sparse length");
        let db = Database::open_in_memory().expect("db");
        HostRepository::new(&db)
            .insert(&host("h-keep", "keep", 1))
            .expect("insert");
        let error = restore_backup_from_dir(&db, &backup_dir, name).expect_err("oversize rejected");
        assert!(matches!(error, RecoveryError::Validation(_)));
        assert_eq!(error.code(), "backup_too_large");
        assert_eq!(ids(&db), vec!["h-keep"]);
        let _ = fs::remove_dir_all(&dir);
    }

    // ---------- 恢复模式 ----------

    #[test]
    fn restore_recovery_database_preserves_original_and_switches_placeholder() {
        let dir = temp_dir("recovery-restore");
        let db_path = dir.join(DB_FILE_NAME);
        let backup_dir = backup_dir_in(&dir);
        let backup_name;
        {
            let real = Database::open(&db_path).expect("open real db");
            let repo = HostRepository::new(&real);
            repo.insert(&host("h-a", "alpha", 1)).expect("insert a");
            let entry = create_backup(&real, &backup_dir, at(1_797_995_045)).expect("backup");
            backup_name = entry.name;
            // 备份后修改原库：当前文件含 h-a + h-b，备份只含 h-a。
            repo.insert(&host("h-b", "beta", 2)).expect("insert b");
        }
        // 模拟 sidecar 文件：必须一并保留为 pre-restore 副本。
        fs::write(dir.join(format!("{DB_FILE_NAME}-wal")), b"OLD-WAL").expect("wal");
        fs::write(dir.join(format!("{DB_FILE_NAME}-shm")), b"OLD-SHM").expect("shm");
        let original_bytes = fs::read(&db_path).expect("read original db");

        // 预置同名 pre-restore 副本，验证冲突时追加序号而不覆盖旧副本。
        let now = at(1_797_995_105); // 03:05:05Z
        let first_preserved = dir.join(format!(
            "{DB_FILE_NAME}.pre-restore-{}",
            compact_timestamp(now)
        ));
        fs::write(&first_preserved, b"older pre-restore copy").expect("existing pre-restore");
        let first_preserved_bytes = fs::read(&first_preserved).expect("read existing copy");

        let placeholder = Database::open_placeholder().expect("placeholder");
        assert_eq!(ids(&placeholder), Vec::<String>::new());
        let outcome =
            restore_recovery_database(&placeholder, &db_path, &backup_dir, &backup_name, now)
                .expect("recovery restore succeeds");
        assert_eq!(outcome.restored_hosts, 1, "only backup contents restored");
        let preserved_name = outcome
            .preserved_original
            .expect("original file preserved in recovery mode");
        assert!(preserved_name.starts_with(&format!("{DB_FILE_NAME}.pre-restore-")));
        assert!(
            preserved_name.ends_with("-1"),
            "collision suffix expected, got {preserved_name}"
        );
        let preserved_path = dir.join(&preserved_name);
        assert!(preserved_path.is_file());
        assert_eq!(
            fs::read(&preserved_path).expect("preserved bytes"),
            original_bytes,
            "original DB content must be preserved intact"
        );
        assert_eq!(
            fs::read(dir.join(format!("{preserved_name}-wal"))).expect("preserved wal"),
            b"OLD-WAL"
        );
        assert_eq!(
            fs::read(dir.join(format!("{preserved_name}-shm"))).expect("preserved shm"),
            b"OLD-SHM"
        );
        assert_eq!(
            fs::read(&first_preserved).expect("existing copy"),
            first_preserved_bytes,
            "pre-existing pre-restore copy must not be overwritten"
        );

        // 占位句柄已切到真实文件：只看到备份里的 h-a，且可写。
        assert_eq!(ids(&placeholder), vec!["h-a"]);
        placeholder.integrity_check().expect("restored db healthy");
        HostRepository::new(&placeholder)
            .insert(&host("h-new", "new", 3))
            .expect("write through reopened db");
        // 新库的默认 WAL 模式：旧 sidecar 内容不得残留在目标路径。
        if let Ok(stale) = fs::read(dir.join(format!("{DB_FILE_NAME}-wal"))) {
            assert_ne!(
                stale, b"OLD-WAL",
                "stale wal must not be paired with new db"
            );
        }
        drop(placeholder);

        let reopened = Database::open(&db_path).expect("reopen restored file");
        assert_eq!(ids(&reopened), vec!["h-a", "h-new"]);
        reopened.integrity_check().expect("reopened healthy");
        // 备份文件本身未被恢复操作删除。
        assert!(backup_dir.join(&backup_name).is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_recovery_database_success_without_collision_names_timestamp() {
        let dir = temp_dir("recovery-restore-plain");
        let db_path = dir.join(DB_FILE_NAME);
        let backup_dir = backup_dir_in(&dir);
        let backup_name;
        {
            let real = Database::open(&db_path).expect("open real db");
            HostRepository::new(&real)
                .insert(&host("h-a", "alpha", 1))
                .expect("insert a");
            backup_name = create_backup(&real, &backup_dir, at(1_797_995_045))
                .expect("backup")
                .name;
        }
        let now = at(1_797_995_105);
        let expected_name = format!("{DB_FILE_NAME}.pre-restore-{}", compact_timestamp(now));
        let placeholder = Database::open_placeholder().expect("placeholder");
        let outcome =
            restore_recovery_database(&placeholder, &db_path, &backup_dir, &backup_name, now)
                .expect("restore");
        assert_eq!(
            outcome.preserved_original.as_deref(),
            Some(expected_name.as_str())
        );
        assert!(dir.join(&expected_name).is_file());
        assert_eq!(ids(&placeholder), vec!["h-a"]);
        drop(placeholder);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_recovery_database_invalid_backup_leaves_original_untouched() {
        let dir = temp_dir("recovery-restore-invalid");
        let db_path = dir.join(DB_FILE_NAME);
        let backup_dir = backup_dir_in(&dir);
        {
            let real = Database::open(&db_path).expect("open real db");
            HostRepository::new(&real)
                .insert(&host("h-original", "original", 1))
                .expect("insert");
        }
        let original_bytes = fs::read(&db_path).expect("original bytes");
        fs::create_dir_all(&backup_dir).expect("backup dir");
        fs::write(backup_dir.join("corrupt.json"), b"not a backup").expect("corrupt backup");

        let placeholder = Database::open_placeholder().expect("placeholder");
        let error =
            restore_recovery_database(&placeholder, &db_path, &backup_dir, "corrupt.json", at(1))
                .expect_err("corrupt backup rejected");
        assert_eq!(error.code(), "backup_invalid");
        assert_eq!(
            fs::read(&db_path).expect("original still present"),
            original_bytes,
            "failed restore must leave the original database untouched"
        );
        let names: Vec<String> = fs::read_dir(&dir)
            .expect("dir")
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        assert!(
            !names.iter().any(|name| name.contains(".pre-restore-")),
            "nothing preserved when validation fails before touching original: {names:?}"
        );
        assert_eq!(
            ids(&placeholder),
            Vec::<String>::new(),
            "placeholder unchanged"
        );

        // 超限备份同样不触碰原文件。
        let huge = "auronex-backup-huge.json";
        File::create(backup_dir.join(huge))
            .expect("huge")
            .set_len(MAX_BACKUP_BYTES as u64 + 1)
            .expect("sparse");
        let error = restore_recovery_database(&placeholder, &db_path, &backup_dir, huge, at(1))
            .expect_err("oversize rejected");
        assert_eq!(error.code(), "backup_too_large");
        assert_eq!(fs::read(&db_path).expect("still present"), original_bytes);
        let _ = fs::remove_dir_all(&dir);
    }

    // ---------- 删除本地数据 ----------

    #[test]
    fn delete_app_data_removes_only_app_local_data_and_keeps_private_files() {
        let dir = temp_dir("delete-data");
        let db_path = dir.join(DB_FILE_NAME);
        let db = Database::open(&db_path).expect("open db");
        HostRepository::new(&db)
            .insert(&host("h-1", "box", 1))
            .expect("insert");
        fs::create_dir_all(dir.join("logs")).expect("logs dir");
        fs::create_dir_all(dir.join("backups")).expect("backups dir");
        fs::create_dir_all(dir.join("keys")).expect("keys dir");
        fs::write(dir.join("logs").join(LOG_FILE_NAME), b"log active\n").expect("log");
        fs::write(
            dir.join("logs").join(format!("{LOG_FILE_NAME}.1")),
            b"log rotated\n",
        )
        .expect("log rotated");
        fs::write(dir.join("logs").join("other.log"), b"keep log\n").expect("other log");
        fs::write(
            dir.join("backups")
                .join("auronex-backup-20261223-030405.json"),
            b"{}",
        )
        .expect("backup");
        fs::write(dir.join("backups").join("keep.txt"), b"keep").expect("backup keep");
        fs::write(dir.join(INFLIGHT_FILE_NAME), b"[]").expect("journal");
        fs::write(dir.join("runtime.marker"), b"marker").expect("marker");
        fs::write(dir.join("keys").join("id_ed25519"), b"private key").expect("key");
        fs::write(dir.join("ssh_config"), b"Host *").expect("ssh config");
        fs::write(dir.join("settings.json"), b"{}").expect("settings");

        let report = delete_app_data(&db, &dir).expect("delete local data");
        assert_eq!(
            report.deleted,
            vec![
                "本地数据库（主机与分组）".to_string(),
                "本地日志".to_string(),
                "备份文件".to_string(),
                "未完成传输记录".to_string(),
            ]
        );
        assert!(!report.incomplete, "全部删除成功时不应标记 incomplete");
        assert!(!db_path.exists(), "database removed");
        assert!(!dir.join(format!("{DB_FILE_NAME}-wal")).exists());
        assert!(!dir.join(format!("{DB_FILE_NAME}-shm")).exists());
        assert!(!dir.join("logs").join(LOG_FILE_NAME).exists());
        assert!(!dir.join("logs").join(format!("{LOG_FILE_NAME}.1")).exists());
        assert!(!dir
            .join("backups")
            .join("auronex-backup-20261223-030405.json")
            .exists());
        assert!(!dir.join(INFLIGHT_FILE_NAME).exists());
        // 保留项：marker、其它日志/备份文件、私钥、SSH config、设置。
        assert!(dir.join("runtime.marker").is_file());
        assert!(dir.join("logs").join("other.log").is_file());
        assert!(dir.join("backups").join("keep.txt").is_file());
        assert!(dir.join("keys").join("id_ed25519").is_file());
        assert!(dir.join("ssh_config").is_file());
        assert!(dir.join("settings.json").is_file());
        // 数据库句柄已切换到内存占位库：可继续使用且不会重建磁盘文件。
        assert_eq!(ids(&db), Vec::<String>::new());
        HostRepository::new(&db)
            .insert(&host("h-after", "after", 2))
            .expect("placeholder writable");
        assert!(
            !db_path.exists(),
            "placeholder must not recreate the deleted file"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_app_data_is_noop_when_nothing_to_delete_except_marker() {
        let dir = temp_dir("delete-none");
        fs::write(dir.join("runtime.marker"), b"marker").expect("marker");
        let db = Database::open_placeholder().expect("placeholder");
        let report = delete_app_data(&db, &dir).expect("delete");
        // 不存在的类别不报错，也不计入"已删除"清单。
        assert!(report.deleted.is_empty(), "nothing existed to delete");
        assert!(!report.incomplete);
        assert!(dir.join("runtime.marker").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn delete_app_data_reports_partial_when_a_category_cannot_be_removed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("delete-partial");
        let db_path = dir.join(DB_FILE_NAME);
        let db = Database::open(&db_path).expect("open db");
        HostRepository::new(&db)
            .insert(&host("h-1", "box", 1))
            .expect("insert");
        let log_dir = dir.join("logs");
        fs::create_dir_all(&log_dir).expect("logs dir");
        fs::write(log_dir.join(LOG_FILE_NAME), b"log\n").expect("log");
        fs::write(dir.join(INFLIGHT_FILE_NAME), b"[]").expect("journal");
        // 日志目录只读：日志无法删除；其它类别仍应尽力删除，且数据库主文件最后才删。
        fs::set_permissions(&log_dir, fs::Permissions::from_mode(0o555)).expect("readonly logs");
        let report = delete_app_data(&db, &dir).expect("partial delete still reports");
        fs::set_permissions(&log_dir, fs::Permissions::from_mode(0o755)).expect("restore perms");
        if std::env::var("USER").as_deref() == Ok("root") {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        assert!(report.incomplete, "日志删除失败必须如实标记 incomplete");
        assert!(log_dir.join(LOG_FILE_NAME).is_file(), "日志保留");
        assert!(
            report
                .deleted
                .contains(&"本地数据库（主机与分组）".to_string()),
            "日志删除失败不应阻止数据库在最后被删除: {:?}",
            report.deleted
        );
        assert!(report.deleted.contains(&"未完成传输记录".to_string()));
        assert!(!report.deleted.contains(&"本地日志".to_string()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn delete_app_data_reports_partial_when_directory_is_unreadable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("delete-unreadable-dir");
        let db_path = dir.join(DB_FILE_NAME);
        let db = Database::open(&db_path).expect("open db");
        HostRepository::new(&db)
            .insert(&host("h-1", "box", 1))
            .expect("insert");
        let log_dir = dir.join("logs");
        fs::create_dir_all(&log_dir).expect("logs dir");
        fs::write(log_dir.join(LOG_FILE_NAME), b"log\n").expect("log");
        // 目录不可读（000）：read_dir 失败必须视为部分失败，不能静默当作"无日志"。
        fs::set_permissions(&log_dir, fs::Permissions::from_mode(0o000)).expect("unreadable logs");
        let report = delete_app_data(&db, &dir).expect("partial delete still reports");
        fs::set_permissions(&log_dir, fs::Permissions::from_mode(0o755)).expect("restore perms");
        if std::env::var("USER").as_deref() == Ok("root") {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        assert!(report.incomplete, "日志目录不可读必须标记 incomplete");
        assert!(log_dir.join(LOG_FILE_NAME).is_file(), "日志应保留");
        assert!(
            !report.deleted.contains(&"本地日志".to_string()),
            "未读取到/未删除的类别不得计入已删除: {:?}",
            report.deleted
        );
        // 数据库仍按"最后删除"策略被删除（它不依赖日志目录可读）。
        assert!(
            report
                .deleted
                .contains(&"本地数据库（主机与分组）".to_string()),
            "数据库主文件应被删除: {:?}",
            report.deleted
        );
        let _ = fs::remove_dir_all(&dir);
    }

    // ---------- 序列化契约 ----------

    #[test]
    fn recovery_types_serialize_camel_case_and_stay_secret_free() {
        let inspection = DbInspection {
            exists: true,
            size_bytes: Some(42),
            integrity: "corrupt".to_string(),
            detail_code: Some("database_corrupt".to_string()),
        };
        let json = serde_json::to_value(&inspection).expect("serialize inspection");
        assert_eq!(json["sizeBytes"], 42);
        assert_eq!(json["detailCode"], "database_corrupt");
        assert!(json.get("size_bytes").is_none());

        let outcome = RestoreOutcome {
            restored_hosts: 3,
            preserved_original: Some("auronex.sqlite.pre-restore-20261223-030405".to_string()),
        };
        let json = serde_json::to_value(&outcome).expect("serialize outcome");
        assert_eq!(json["restoredHosts"], 3);
        assert_eq!(
            json["preservedOriginal"],
            "auronex.sqlite.pre-restore-20261223-030405"
        );

        let entry = BackupEntry {
            name: "auronex-backup-20261223-030405.json".to_string(),
            size_bytes: 128,
            created_at: Some("2026-12-23T03:04:05Z".to_string()),
        };
        let json = serde_json::to_value(&entry).expect("serialize backup");
        assert_eq!(json["sizeBytes"], 128);
        assert_eq!(json["createdAt"], "2026-12-23T03:04:05Z");

        let failure = serde_json::to_string(&DbFailureCode::DatabaseCorrupt).expect("serialize");
        assert_eq!(failure, "\"database_corrupt\"");
        let failure = serde_json::to_string(&DbFailureCode::DatabaseTooNew).expect("serialize");
        assert_eq!(failure, "\"database_too_new\"");
    }

    #[test]
    fn backup_name_and_created_at_are_inverse() {
        for seconds in [0i64, 1_797_995_045, 1_709_251_199, 4_107_542_400] {
            let name = backup_file_name(at(seconds));
            assert!(validate_backup_name(&name).is_ok(), "name {name}");
            let created = created_at_from_name(&name).expect("parse created_at");
            assert_eq!(created, format_utc_iso(at(seconds)), "name {name}");
        }
        assert_eq!(
            backup_file_name(at(0)),
            "auronex-backup-19700101-000000.json"
        );
        assert!(created_at_from_name("manual.json").is_none());
        assert!(created_at_from_name("auronex-backup-20261399-999999.json").is_none());
    }
}
