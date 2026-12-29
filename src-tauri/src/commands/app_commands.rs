//! 应用级命令（阶段 9）：关于、启动恢复状态、本地日志、数据库恢复/备份、
//! 数据保留与删除、外部链接（PRD §11/§12/§13；RT-11-14/15/16；RT-12-11/12；
//! RT-13-01/02/03/08/09）。
//!
//! 安全约束：
//! - 所有命令只返回安全字段：不返回凭据、不返回完整日志原文之外的秘密，
//!   日志只记录白名单字段（category/result/error_code），**不记录 URL、路径、
//!   用户输入或任何秘密**；
//! - 数据库不可用时（恢复模式）不读写占位库：备份创建直接拒绝，删除数据后
//!   必须重建空库并重新标记可用；
//! - 删除本地数据必须提供精确确认短语，且只删除本应用本地数据（数据库、
//!   已保存的密码（本机加密文件）、日志、备份与未完成传输记录），不清除私钥、
//!   SSH config 或远端数据；
//! - 外部链接在命令层再次通过官方白名单校验后才交给系统浏览器（`platform::browser`），
//!   不经 shell，不使用内嵌浏览器。

use std::path::Path;
use std::time::SystemTime;

use tauri::State;

use crate::app::state::AppState;
use crate::platform::browser;
use crate::platform::preflight;
use auronex_core::security::url_policy::{
    validate_external_url, OFFICIAL_RELEASE_PAGE, OFFICIAL_REPO_URL,
};
use auronex_core::storage::recovery::{
    backup_path, classify_open_error, create_backup, delete_app_data, inspect_database,
    list_backups, restore_backup_from_dir, restore_recovery_database, RecoveryError,
};
use auronex_core::telemetry::log_store::LogView;

pub use crate::platform::preflight::EnvironmentReport;
pub use auronex_core::storage::recovery::{BackupEntry, DbInspection, RestoreOutcome};
pub use auronex_core::telemetry::startup::{AbnormalExitInfo, UnfinishedTransfer};

/// 应用展示名（关于页标题）。
pub const APP_NAME: &str = "Auronex Remote Access Studio";
/// 许可证说明：应用自身以免费专有授权（Auronex Proprietary License）发布，
/// 全文见仓库根 `LICENSE`；第三方组件许可证见 `docs/LICENSE_AUDIT.md`。
pub const APP_LICENSE_NOTE: &str =
    "Auronex Proprietary License（免费专有授权，Copyright (c) 2026 Wylnexus；全文见仓库根 LICENSE）；第三方组件许可证见 docs/LICENSE_AUDIT.md";
/// 删除本地数据的精确确认短语；前端需用户输入同值（二次确认）。
pub const DELETE_CONFIRMATION_PHRASE: &str = "删除本地数据";

/// 删除本地数据时将删除的项（与 `storage::recovery::delete_app_data` 返回的
/// 中文标签保持一致，`data_retention_preview` 与执行结果共用同一组文案）。
pub const DELETE_LABEL_DATABASE: &str = "本地数据库（主机与分组）";
pub const DELETE_LABEL_LOGS: &str = "本地日志";
pub const DELETE_LABEL_BACKUPS: &str = "备份文件";
pub const DELETE_LABEL_SFTP_JOURNAL: &str = "未完成传输记录";
pub const DELETE_LABEL_CREDENTIALS: &str = "已保存的密码（本机加密）";

/// 删除本地数据时明确保留的项。
pub const KEEP_LABEL_MARKER: &str = "异常退出运行标记（runtime.marker）";
pub const KEEP_LABEL_PRIVATE_KEYS: &str = "私钥文件";
pub const KEEP_LABEL_SSH_CONFIG: &str = "SSH config";
pub const KEEP_LABEL_REMOTE: &str = "远端服务器上的数据";

/// 密码存储说明（删除本地数据预览与确认文案使用）。
pub const CREDENTIAL_NOTE: &str = "删除仅限本应用本地数据（本地数据库与主机配置、已保存的密码（本机加密文件）、\
日志、备份与未完成传输记录）。已保存密码会随本操作删除，不使用系统钥匙串。私钥、SSH config、远端服务器上的数据均不受影响。";

/// 命令错误：稳定 `code` + 简短中文原因；不含路径、URL 或秘密。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppCommandError {
    pub code: String,
    pub message: String,
}

impl AppCommandError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        AppCommandError {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// 应用元信息（关于页；`license_pending` 为 true 表示应用自身许可证待确认）。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    pub license_pending: bool,
    pub official_release_page: &'static str,
    pub official_repo_url: &'static str,
}

/// 数据库可用状态（恢复模式下 `available=false` 且带稳定失败原因码）。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DbStatus {
    pub available: bool,
    pub failure_code: Option<String>,
}

/// 启动恢复状态（`startup_status` 返回；`environment` 每次调用重新预检）。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StartupStatus {
    pub abnormal_exit: Option<AbnormalExitInfo>,
    pub db: DbStatus,
    pub unfinished_transfers: Vec<UnfinishedTransfer>,
    pub data_dir: String,
    pub log_dir: String,
    pub backup_dir: String,
    pub app_version: String,
    pub environment: EnvironmentReport,
}

/// 删除本地数据前的预览：将删除项、将保留项与密码存储说明。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DataRetentionPreview {
    pub data_dir: String,
    pub will_delete: Vec<String>,
    pub will_keep: Vec<String>,
    pub credential_note: String,
}

/// 删除本地数据的结果：实际删除项的中文标签 + 是否存在未完成项。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeleteDataResult {
    pub deleted: Vec<String>,
    /// true 表示至少一类本地数据未能删除（如目录只读）；`deleted` 只列实际删除项。
    pub incomplete: bool,
}

/// 把路径转成前端展示字符串（仅用于状态展示，不写入日志）。
fn path_display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// 构造启动恢复状态；环境预检每次重新计算（支持"重试检查"）。
fn build_startup_status(state: &AppState) -> StartupStatus {
    let snapshot = state.runtime.startup_snapshot();
    let paths = &state.runtime.paths;
    StartupStatus {
        abnormal_exit: snapshot.abnormal_exit,
        db: DbStatus {
            available: snapshot.db_available,
            failure_code: snapshot.db_failure_code,
        },
        unfinished_transfers: snapshot.unfinished_transfers,
        data_dir: path_display(&paths.data_dir),
        log_dir: path_display(&paths.log_dir),
        backup_dir: path_display(&paths.backup_dir),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        environment: preflight::current_report(&paths.data_dir),
    }
}

/// 读取本地错误日志视图；日志目录不可读时由日志层返回空视图（`truncated=false`）。
fn inspect_logs_for_state(state: &AppState) -> LogView {
    state.runtime.log.read_view()
}

/// 清除本地错误日志（仅日志文件），随后记录一条 `log/cleared/none` 日志。
fn clear_logs_for_state(state: &AppState) -> usize {
    let removed = state.runtime.log.clear();
    state.runtime.record("log", "cleared", "none");
    removed
}

/// 检查本地数据库：可用时对当前连接做 `PRAGMA integrity_check`；不可用
/// （恢复模式）时只读检查磁盘文件，绝不修改/重建/覆盖。
fn inspect_database_for_state(state: &AppState) -> DbInspection {
    let db_path = &state.runtime.paths.db_path;
    if state.runtime.db_available() {
        let metadata = std::fs::metadata(db_path).ok();
        let exists = metadata.is_some();
        let size_bytes = metadata.map(|meta| meta.len());
        match state.db.integrity_check() {
            Ok(()) => DbInspection {
                exists,
                size_bytes,
                integrity: "ok".to_string(),
                detail_code: None,
            },
            Err(error) => {
                let failure = classify_open_error(&error);
                DbInspection {
                    exists,
                    size_bytes,
                    integrity: "corrupt".to_string(),
                    detail_code: Some(failure.as_str().to_string()),
                }
            }
        }
    } else {
        inspect_database(db_path)
    }
}

/// 重试打开数据库：已可用时直接返回状态；否则把占位库切换到真实文件。
/// 成功 → 标记可用并记录 `recovery/db_retry/ok`；失败 → 记录稳定原因码。
fn retry_database(state: &AppState) -> Result<StartupStatus, AppCommandError> {
    if state.runtime.db_available() {
        return Ok(build_startup_status(state));
    }
    match state.db.reopen_at(&state.runtime.paths.db_path) {
        Ok(()) => {
            state.runtime.mark_db_available(true, None);
            state.runtime.record("recovery", "db_retry", "ok");
            Ok(build_startup_status(state))
        }
        Err(error) => {
            let failure = classify_open_error(&error);
            let code = failure.as_str();
            state
                .runtime
                .mark_db_available(false, Some(code.to_string()));
            state.runtime.record("recovery", "db_retry", code);
            Err(AppCommandError::new(code, failure.user_reason()))
        }
    }
}

/// 创建本地备份（仅主机白名单字段，无秘密）。数据库不可用时拒绝，
/// 避免把占位空库当作真实数据导出；创建前执行完整性检查（PRD §11），
/// 损坏库不产出"看似成功"的备份（RT-11-16）。
fn create_backup_for_state(state: &AppState) -> Result<BackupEntry, AppCommandError> {
    if !state.runtime.db_available() {
        return Err(AppCommandError::new(
            "db_unavailable",
            "本地数据库暂不可用，请先在恢复界面处理后再创建备份",
        ));
    }
    if state.db.integrity_check().is_err() {
        state
            .runtime
            .record("backup", "failed", "database_integrity_failed");
        return Err(AppCommandError::new(
            "database_integrity_failed",
            "本地数据库完整性检查未通过，未创建备份；请先在“帮助与关于 → 数据与卸载”检查数据库或从备份恢复",
        ));
    }
    let backup_dir = &state.runtime.paths.backup_dir;
    match create_backup(&state.db, backup_dir, SystemTime::now()) {
        Ok(entry) => {
            state.runtime.record("backup", "created", "ok");
            Ok(entry)
        }
        Err(error) => {
            let code = error.code();
            state.runtime.record("backup", "failed", code);
            Err(AppCommandError::new(code, error.message()))
        }
    }
}

/// 从指定备份恢复：先校验备份名（非法 → `backup_invalid_name`）。
///
/// - 数据库可用且完整性检查通过：事务恢复（原行失败回滚，不替换文件）。
/// - 数据库不可用，或可打开但完整性检查失败：先释放句柄，再走文件级恢复
///   （原 DB 及侧车保留为 `*.pre-restore-*` 副本，临时库校验后原子切换）；
///   失败时尽力回滚并重新挂回原库，无法挂回则标记数据库不可用。
fn restore_backup_for_state(
    state: &AppState,
    name: &str,
) -> Result<RestoreOutcome, AppCommandError> {
    let paths = &state.runtime.paths;
    if let Err(error) = backup_path(&paths.backup_dir, name) {
        state
            .runtime
            .record("recovery", "restore", "backup_invalid_name");
        return Err(AppCommandError::new("backup_invalid_name", error.message()));
    }

    let was_available = state.runtime.db_available();
    let outcome = if was_available && state.db.integrity_check().is_ok() {
        restore_backup_from_dir(&state.db, &paths.backup_dir, name)
    } else {
        // 恢复模式，或数据库可打开但完整性检查失败：释放句柄后走文件级恢复，
        // 先保留原文件再原子切换；失败时尽量把原库挂回，保持状态一致。
        if was_available {
            state
                .runtime
                .record("recovery", "restore", "database_integrity_failed");
            // 句柄即将切到占位库：先标记不可用，避免异步命令在切换窗口读写占位库。
            state
                .runtime
                .mark_db_available(false, Some("database_integrity_failed".to_string()));
        }
        match state.db.reopen_placeholder() {
            Ok(()) => {
                let result = restore_recovery_database(
                    &state.db,
                    &paths.db_path,
                    &paths.backup_dir,
                    name,
                    SystemTime::now(),
                );
                match &result {
                    Ok(_) => state.runtime.mark_db_available(true, None),
                    Err(_) => {
                        // 仅当原库文件仍在时才尝试挂回；若文件已被移除/回滚失败，
                        // 保持占位库并标记不可用，让恢复面板提示而不是新建空库冒充成功。
                        if paths.db_path.exists() {
                            match state.db.reopen_at(&paths.db_path) {
                                Ok(()) => state.runtime.mark_db_available(true, None),
                                Err(reopen_error) => {
                                    let failure = classify_open_error(&reopen_error);
                                    state.runtime.mark_db_available(
                                        false,
                                        Some(failure.as_str().to_string()),
                                    );
                                }
                            }
                        } else {
                            state.runtime.mark_db_available(
                                false,
                                Some("restore_switch_failed".to_string()),
                            );
                        }
                    }
                }
                result
            }
            Err(_) => {
                // 占位切换失败时原连接仍有效；恢复此前可用标记。
                if was_available {
                    state.runtime.mark_db_available(true, None);
                }
                Err(RecoveryError::Io("restore_prepare_failed"))
            }
        }
    };

    match outcome {
        Ok(outcome) => {
            state.runtime.record("recovery", "restore", "ok");
            Ok(outcome)
        }
        Err(error) => {
            let code = error.code();
            state.runtime.record("recovery", "restore", code);
            Err(AppCommandError::new(code, error.message()))
        }
    }
}

/// 删除本地数据前的保留/删除清单预览（纯数据，不触碰磁盘）。
fn retention_preview_for_state(state: &AppState) -> DataRetentionPreview {
    DataRetentionPreview {
        data_dir: path_display(&state.runtime.paths.data_dir),
        will_delete: vec![
            DELETE_LABEL_DATABASE.to_string(),
            DELETE_LABEL_LOGS.to_string(),
            DELETE_LABEL_BACKUPS.to_string(),
            DELETE_LABEL_SFTP_JOURNAL.to_string(),
            DELETE_LABEL_CREDENTIALS.to_string(),
        ],
        will_keep: vec![
            KEEP_LABEL_MARKER.to_string(),
            KEEP_LABEL_PRIVATE_KEYS.to_string(),
            KEEP_LABEL_SSH_CONFIG.to_string(),
            KEEP_LABEL_REMOTE.to_string(),
        ],
        credential_note: CREDENTIAL_NOTE.to_string(),
    }
}

/// 删除本地数据：必须提供精确确认短语；只删除本应用本地数据，随后重建
/// 空数据库并重新标记可用。私钥、SSH config、远端与运行标记保留；已保存的
/// 密码（本机加密文件）随本地数据一并删除。
///
/// 删除是"尽力而为、逐类继续"的：`delete_app_data` 最后才删数据库主文件，
/// 单个类别失败时返回 `incomplete=true` 与实际已删除清单；仅当无法释放
/// 数据库句柄时返回错误（此时未删除任何文件）。随后总是尝试重建/重新打开
/// 数据库以保持状态一致：数据库主文件未被删则挂回原库（主机/分组保留），
/// 已删则创建空库。
fn delete_data_for_state(
    state: &AppState,
    confirmation: &str,
) -> Result<DeleteDataResult, AppCommandError> {
    if confirmation != DELETE_CONFIRMATION_PHRASE {
        // 不记录用户输入内容，仅返回稳定错误码；此时不触碰任何文件。
        return Err(AppCommandError::new(
            "confirmation_required",
            "未确认删除：请输入“删除本地数据”后再执行",
        ));
    }

    let paths = &state.runtime.paths;
    let report = match delete_app_data(&state.db, &paths.data_dir) {
        Ok(report) => report,
        Err(error) => {
            // 仅"无法释放数据库句柄"会走这里（尚未删除任何文件）；把真实文件
            // 重新挂回，避免出现"状态可用但句柄是空占位库"的不一致。
            let code = error.code();
            if state.runtime.db_available() {
                if let Err(reopen_error) = state.db.reopen_at(&paths.db_path) {
                    let failure = classify_open_error(&reopen_error);
                    let reopen_code = failure.as_str();
                    state
                        .runtime
                        .mark_db_available(false, Some(reopen_code.to_string()));
                    state.runtime.record("data", "failed", reopen_code);
                    return Err(AppCommandError::new(
                        reopen_code,
                        "删除本地数据失败，且数据库无法重新打开；请在恢复界面检查后重试",
                    ));
                }
            }
            state.runtime.record("data", "failed", code);
            return Err(AppCommandError::new(code, error.message()));
        }
    };

    // 无论是否部分删除，都重新打开/重建数据库：主库仍在则挂回原数据，
    // 已删除则创建空库。失败时标记不可用，由恢复界面提示重试。
    if let Err(error) = state.db.reopen_at(&paths.db_path) {
        let failure = classify_open_error(&error);
        let code = failure.as_str();
        state
            .runtime
            .mark_db_available(false, Some(code.to_string()));
        state.runtime.record("data", "failed", code);
        let hint = if report.incomplete {
            "本地数据删除未完成，且数据库无法重新打开；请在恢复界面检查后重试"
        } else {
            "本地数据已删除，但重建空数据库失败；请检查数据目录权限后在恢复界面重试"
        };
        return Err(AppCommandError::new(code, hint));
    }

    let mut deleted = report.deleted;
    let mut incomplete = report.incomplete;
    // 本机加密保存的密码属于本地数据，随同删除；失败时如实标记 incomplete。
    match state.clear_saved_passwords() {
        Ok(true) => deleted.push(DELETE_LABEL_CREDENTIALS.to_string()),
        Ok(false) => {}
        Err(_) => {
            incomplete = true;
            state
                .runtime
                .record("credential", "cleanup", "delete_failed");
        }
    }
    state.runtime.mark_db_available(true, None);
    if incomplete {
        state.runtime.record("data", "deleted", "partial");
    } else {
        state.runtime.record("data", "deleted", "ok");
    }
    Ok(DeleteDataResult {
        deleted,
        incomplete,
    })
}

/// 外部链接打开逻辑（可注入启动器便于单测；生产使用 `platform::browser`）。
///
/// 校验通过后才调用 `launch`；日志只记录 `external_link/opened|failed|rejected`，
/// 绝不记录完整 URL。非法 URL 不会触发任何进程启动。
fn open_external_url_with<F>(state: &AppState, url: &str, launch: F) -> Result<(), AppCommandError>
where
    F: FnOnce(&str) -> Result<(), &'static str>,
{
    if let Err(rejection) = validate_external_url(url) {
        state
            .runtime
            .record("external_link", "rejected", rejection.code());
        return Err(AppCommandError::new(
            "url_not_allowed",
            "只允许打开官方仓库或官方发布页的 HTTPS 链接",
        ));
    }

    match launch(url) {
        Ok(()) => {
            state.runtime.record("external_link", "opened", "ok");
            Ok(())
        }
        Err(code) => {
            state.runtime.record("external_link", "failed", code);
            Err(AppCommandError::new(
                code,
                "无法通过系统浏览器打开链接；请手动复制官方链接到浏览器打开",
            ))
        }
    }
}

/// 读取应用元信息（应用名、版本、许可证状态、官方发布页）。
#[tauri::command(rename_all = "camelCase")]
pub fn app_info() -> AppInfo {
    AppInfo {
        name: APP_NAME,
        version: env!("CARGO_PKG_VERSION"),
        license: APP_LICENSE_NOTE,
        license_pending: false,
        official_release_page: OFFICIAL_RELEASE_PAGE,
        official_repo_url: OFFICIAL_REPO_URL,
    }
}

/// 读取启动恢复状态（异常退出、数据库状态、未完成传输、环境预检）。
#[tauri::command(rename_all = "camelCase")]
pub fn startup_status(state: State<'_, AppState>) -> StartupStatus {
    build_startup_status(&state)
}

/// 读取本地错误日志视图（仅白名单字段行；截断时 `truncated=true`）。
#[tauri::command(rename_all = "camelCase")]
pub fn inspect_logs(state: State<'_, AppState>) -> LogView {
    inspect_logs_for_state(&state)
}

/// 清除本地错误日志；只清理日志文件，不删除主机配置、数据库或备份。
#[tauri::command(rename_all = "camelCase")]
pub fn clear_logs(state: State<'_, AppState>) -> usize {
    clear_logs_for_state(&state)
}

/// 只读检查本地数据库文件/连接（不修改、不重建、不覆盖）。
#[tauri::command(rename_all = "camelCase")]
pub fn recovery_inspect_db(state: State<'_, AppState>) -> DbInspection {
    inspect_database_for_state(&state)
}

/// 重试打开数据库；成功后恢复业务命令。
#[tauri::command(rename_all = "camelCase")]
pub fn recovery_retry(state: State<'_, AppState>) -> Result<StartupStatus, AppCommandError> {
    retry_database(&state)
}

/// 列出本地备份（仅主机白名单字段，无秘密）。
#[tauri::command(rename_all = "camelCase")]
pub fn backup_list(state: State<'_, AppState>) -> Vec<BackupEntry> {
    list_backups(&state.runtime.paths.backup_dir)
}

/// 创建新的本地备份；数据库不可用时返回 `db_unavailable`。
#[tauri::command(rename_all = "camelCase")]
pub fn backup_create(state: State<'_, AppState>) -> Result<BackupEntry, AppCommandError> {
    create_backup_for_state(&state)
}

/// 从指定备份恢复主机与分组；恢复前保留原数据库文件（pre-restore 副本）。
#[tauri::command(rename_all = "camelCase")]
pub fn backup_restore(
    state: State<'_, AppState>,
    name: String,
) -> Result<RestoreOutcome, AppCommandError> {
    restore_backup_for_state(&state, &name)
}

/// 删除本地数据前的预览：将删除项、将保留项与密码存储说明。
#[tauri::command(rename_all = "camelCase")]
pub fn data_retention_preview(state: State<'_, AppState>) -> DataRetentionPreview {
    retention_preview_for_state(&state)
}

/// 删除本地数据；`confirmation` 必须精确为“删除本地数据”。
#[tauri::command(rename_all = "camelCase")]
pub fn delete_local_data(
    state: State<'_, AppState>,
    confirmation: String,
) -> Result<DeleteDataResult, AppCommandError> {
    delete_data_for_state(&state, &confirmation)
}

/// 在系统浏览器中打开官方链接；命令层再次按官方 URL 白名单校验。
#[tauri::command(rename_all = "camelCase")]
pub fn open_external_url(state: State<'_, AppState>, url: String) -> Result<(), AppCommandError> {
    open_external_url_with(&state, &url, browser::open_url_in_system_browser)
}

/// 第三方组件许可证与通知全文（应用内"关于 → 查看第三方通知"）。
///
/// 文本与仓库根 `THIRD-PARTY-NOTICES.md` 同源（编译期嵌入），随安装包分发，
/// 跨平台一致；应用自身许可证仍待确认（Q-18），本文件不臆造应用许可。
pub const THIRD_PARTY_NOTICES_MARKDOWN: &str = include_str!("../../../THIRD-PARTY-NOTICES.md");

/// 第三方通知文档（标题 + Markdown 全文）。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThirdPartyNotices {
    pub title: &'static str,
    pub content: &'static str,
}

/// 返回第三方组件许可证与通知全文（只读；不含秘密）。
#[tauri::command(rename_all = "camelCase")]
pub fn third_party_notices() -> ThirdPartyNotices {
    ThirdPartyNotices {
        title: "第三方组件许可证与通知",
        content: THIRD_PARTY_NOTICES_MARKDOWN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use auronex_core::adapters::sftp::SftpManager;
    use auronex_core::adapters::ssh::{NullEventSink, SshManager};
    use auronex_core::runtime::{AppRuntime, RuntimePaths};
    use auronex_core::storage::Database;
    use auronex_core::telemetry::log_store::{LocalLog, LogPolicy};
    use auronex_core::telemetry::startup::StartupReport;

    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn unique_temp_dir(label: &str) -> PathBuf {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-app-commands-test-{}-{label}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("测试临时目录可创建");
        dir
    }

    /// 关闭 WAL 旁路文件，便于模拟"损坏的数据库文件"。
    fn remove_sqlite_sidecars(db_path: &Path) {
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
    }

    fn insert_host(db: &Database, id: &str, name: &str) {
        db.conn()
            .execute(
                "INSERT INTO hosts (id, name, group_id, address, port, username, tags, credential_ref, updated_at)
                 VALUES (?1, ?2, NULL, '10.0.0.1', 22, 'deploy', '[]', NULL, 1700000000)",
                rusqlite::params![id, name],
            )
            .expect("插入主机");
    }

    fn host_count(db: &Database) -> i64 {
        db.conn()
            .query_row("SELECT COUNT(*) FROM hosts", [], |row| row.get(0))
            .expect("统计主机数")
    }

    fn host_name(db: &Database, id: &str) -> Option<String> {
        db.conn()
            .query_row("SELECT name FROM hosts WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .ok()
    }

    #[derive(Clone, Copy)]
    enum DbMode {
        /// 真实文件数据库（正常模式）。
        File,
        /// 内存占位库（恢复模式，`db_available=false`）。
        Placeholder,
    }

    /// 测试上下文：真实 `AppState` + 独立临时数据目录，Drop 时先释放状态再清理目录。
    struct TestContext {
        state: Option<AppState>,
        data_dir: PathBuf,
        db_path: PathBuf,
    }

    impl TestContext {
        fn new(label: &str, mode: DbMode) -> Self {
            let startup = match mode {
                DbMode::File => StartupReport {
                    db_available: true,
                    ..StartupReport::default()
                },
                DbMode::Placeholder => StartupReport {
                    db_available: false,
                    db_failure_code: Some("database_corrupt".to_string()),
                    ..StartupReport::default()
                },
            };
            Self::with_startup(label, mode, startup)
        }

        fn with_startup(label: &str, mode: DbMode, startup: StartupReport) -> Self {
            let data_dir = unique_temp_dir(label);
            Self::from_dir(data_dir, mode, startup)
        }

        fn from_dir(data_dir: PathBuf, mode: DbMode, startup: StartupReport) -> Self {
            let paths = RuntimePaths::from_data_dir(data_dir.clone());
            let _ = std::fs::create_dir_all(&paths.data_dir);
            let _ = std::fs::create_dir_all(&paths.log_dir);
            let _ = std::fs::create_dir_all(&paths.backup_dir);
            let db_path = paths.db_path.clone();
            let db = match mode {
                DbMode::File => Arc::new(Database::open(&db_path).expect("打开真实数据库")),
                DbMode::Placeholder => {
                    Arc::new(Database::open_placeholder().expect("打开占位数据库"))
                }
            };
            let log = LocalLog::start(paths.log_dir.clone(), LogPolicy::default());
            let runtime = Arc::new(AppRuntime::new(paths, log, startup));
            let ssh = Arc::new(SshManager::new(Arc::clone(&db), Arc::new(NullEventSink)));
            let sftp = Arc::new(SftpManager::new(Arc::clone(&db)));
            let state = AppState::new(db, ssh, sftp, runtime);
            TestContext {
                state: Some(state),
                data_dir,
                db_path,
            }
        }

        fn state(&self) -> &AppState {
            self.state.as_ref().expect("状态尚未释放")
        }

        fn paths(&self) -> RuntimePaths {
            RuntimePaths::from_data_dir(self.data_dir.clone())
        }
    }

    impl Drop for TestContext {
        fn drop(&mut self) {
            // 先释放 AppState（日志 worker 线程句柄），再清理临时目录。
            let _ = self.state.take();
            let _ = std::fs::remove_dir_all(&self.data_dir);
        }
    }

    fn log_text(state: &AppState) -> String {
        state.runtime.log.flush();
        state.runtime.log.read_view().lines.join("\n")
    }

    #[test]
    fn app_info_exposes_name_version_license_and_official_links() {
        let info = app_info();
        assert_eq!(info.name, "Auronex Remote Access Studio");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert!(!info.license_pending);
        assert!(info.license.contains("Auronex Proprietary License"));
        assert!(info.license.contains("Copyright (c) 2026 Wylnexus"));
        assert!(info.license.contains("docs/LICENSE_AUDIT.md"));
        assert_eq!(info.official_release_page, OFFICIAL_RELEASE_PAGE);
        assert_eq!(info.official_repo_url, OFFICIAL_REPO_URL);
        // 关于页的官方链接必须能通过外部链接白名单。
        assert_eq!(validate_external_url(info.official_release_page), Ok(()));
        assert_eq!(validate_external_url(info.official_repo_url), Ok(()));
    }

    #[test]
    fn third_party_notices_embed_generated_document_without_local_paths() {
        let notices = third_party_notices();
        assert_eq!(notices.title, "第三方组件许可证与通知");
        assert!(
            notices.content.len() > 1000,
            "通知应包含生成的第三方组件与许可文本"
        );
        assert!(notices.content.contains("MIT"), "应包含 MIT 许可声明");
        assert!(
            notices.content.contains("Apache-2.0"),
            "应包含 Apache-2.0 许可声明"
        );
        assert!(
            notices.content.contains("generate_notices.py"),
            "应说明来源/更新方式"
        );
        assert!(
            notices.content.contains("应用自身许可证"),
            "应披露应用自身许可证为 Auronex Proprietary License"
        );
        // 不得把构建机/维护者本机绝对路径带入应用内文本。
        assert!(!notices.content.contains("/Users/"));
        assert!(!notices.content.contains("/home/"));
        let json = serde_json::to_value(&notices).expect("序列化");
        assert_eq!(json["title"], "第三方组件许可证与通知");
        assert!(json["content"]
            .as_str()
            .is_some_and(|text| !text.is_empty()));
    }

    #[test]
    fn app_info_serializes_camel_case_for_frontend() {
        let json = serde_json::to_value(app_info()).expect("序列化");
        for key in [
            "name",
            "version",
            "license",
            "licensePending",
            "officialReleasePage",
            "officialRepoUrl",
        ] {
            assert!(json.get(key).is_some(), "缺少字段 {key}: {json}");
        }
        assert_eq!(json["licensePending"], false);
        assert!(json.get("license_pending").is_none());
    }

    #[test]
    fn startup_status_reports_paths_environment_and_db_status() {
        let ctx = TestContext::new("startup-basic", DbMode::File);
        let status = build_startup_status(ctx.state());
        assert!(status.abnormal_exit.is_none());
        assert!(status.unfinished_transfers.is_empty());
        assert!(status.db.available);
        assert!(status.db.failure_code.is_none());
        assert_eq!(status.data_dir, ctx.data_dir.to_string_lossy());
        assert_eq!(status.log_dir, ctx.paths().log_dir.to_string_lossy());
        assert_eq!(status.backup_dir, ctx.paths().backup_dir.to_string_lossy());
        assert_eq!(status.app_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(
            status.environment.os,
            preflight::current_report(&ctx.data_dir).os
        );
        assert_eq!(
            status.environment.minimum_os,
            preflight::minimum_os_for(&status.environment.os)
        );
        if cfg!(target_os = "macos") {
            assert!(status.environment.supported, "当前 macOS 环境应通过预检");
            assert!(status.environment.minimum_os.contains("macOS"));
        }

        let json = serde_json::to_value(&status).expect("序列化");
        for key in [
            "abnormalExit",
            "db",
            "unfinishedTransfers",
            "dataDir",
            "logDir",
            "backupDir",
            "appVersion",
            "environment",
        ] {
            assert!(json.get(key).is_some(), "缺少字段 {key}: {json}");
        }
        assert!(json["db"].get("failureCode").is_some());
        assert!(json["db"].get("available").is_some());
    }

    #[test]
    fn startup_status_carries_abnormal_exit_and_unfinished_transfers() {
        let startup = StartupReport {
            abnormal_exit: Some(AbnormalExitInfo {
                marker_started_at: "2026-12-23T03:04:05Z".to_string(),
                marker_version: "0.1.0".to_string(),
                marker_pid: 4242,
            }),
            db_available: true,
            db_failure_code: None,
            unfinished_transfers: vec![UnfinishedTransfer {
                task_id: "t-1".to_string(),
                kind: "download".to_string(),
                host_id: "h-1".to_string(),
                local_path: Some("/tmp/report.txt".to_string()),
                remote_path: "/srv/report.txt".to_string(),
                status: "interrupted".to_string(),
                partial_file: true,
            }],
        };
        let ctx = TestContext::with_startup("startup-abnormal", DbMode::File, startup);
        let status = build_startup_status(ctx.state());
        let abnormal = status.abnormal_exit.as_ref().expect("应携带异常退出信息");
        assert_eq!(abnormal.marker_pid, 4242);
        assert_eq!(abnormal.marker_version, "0.1.0");
        assert_eq!(status.unfinished_transfers.len(), 1);
        let transfer = &status.unfinished_transfers[0];
        assert_eq!(transfer.status, "interrupted");
        assert!(transfer.partial_file);
        let json = serde_json::to_value(&status).expect("序列化");
        assert_eq!(json["abnormalExit"]["markerPid"], 4242);
        assert_eq!(json["unfinishedTransfers"][0]["partialFile"], true);
        assert_eq!(json["unfinishedTransfers"][0]["status"], "interrupted");
    }

    #[test]
    fn startup_status_recovery_mode_exposes_failure_code() {
        let ctx = TestContext::new("startup-recovery", DbMode::Placeholder);
        let status = build_startup_status(ctx.state());
        assert!(status.abnormal_exit.is_none());
        assert!(!status.db.available);
        assert_eq!(status.db.failure_code.as_deref(), Some("database_corrupt"));
        let json = serde_json::to_value(&status).expect("序列化");
        assert_eq!(json["db"]["available"], false);
        assert_eq!(json["db"]["failureCode"], "database_corrupt");
    }

    #[test]
    fn inspect_and_clear_logs_only_touch_log_files() {
        let ctx = TestContext::new("logs", DbMode::File);
        let state = ctx.state();
        state.runtime.record("ssh", "failed", "auth_failed");
        state.runtime.record("sftp", "failed", "io_error");
        state.runtime.log.flush();

        let view = inspect_logs_for_state(state);
        assert_eq!(view.lines.len(), 2, "应读到两条日志: {:?}", view.lines);
        assert!(view.lines[0].contains("category=ssh"));
        assert!(view.lines[0].contains("error_code=auth_failed"));
        assert!(view.lines[1].contains("category=sftp"));
        assert!(!view.truncated);
        assert!(view.total_bytes > 0);

        // 非日志文件必须保留。
        let keep_file = state.runtime.paths.log_dir.join("keep-me.txt");
        std::fs::write(&keep_file, b"keep").expect("写入非日志文件");

        let removed = clear_logs_for_state(state);
        assert_eq!(removed, 1, "只删除 auronex.log 一个文件");
        state.runtime.log.flush();
        let after = inspect_logs_for_state(state);
        let joined = after.lines.join("\n");
        assert!(
            !joined.contains("auth_failed"),
            "清除后旧日志不应保留: {joined}"
        );
        assert!(
            joined.contains("category=log result=cleared error_code=none"),
            "清除后应记录 log/cleared/none: {joined}"
        );
        assert!(keep_file.exists(), "clear 不得删除非日志文件");
        assert!(state.runtime.paths.db_path.exists(), "clear 不得删除数据库");
    }

    #[test]
    fn inspect_logs_returns_empty_view_when_log_dir_unreadable() {
        let ctx = TestContext::new("logs-unreadable", DbMode::File);
        let state = ctx.state();
        // 用同名普通文件占位日志目录，模拟目录不可读/不可用。
        let log_dir = state.runtime.paths.log_dir.clone();
        let _ = std::fs::remove_dir_all(&log_dir);
        std::fs::write(&log_dir, b"not a directory").expect("用普通文件替换日志目录");
        let view = inspect_logs_for_state(state);
        assert!(
            view.lines.is_empty(),
            "不可读时应返回空视图: {:?}",
            view.lines
        );
        assert!(!view.truncated, "空视图不应标记截断");
        // 日志失败不影响命令返回；clear 也不得 panic。
        let removed = clear_logs_for_state(state);
        assert_eq!(removed, 0);
        // 等待日志 worker 处理完（失败）队列，避免后台线程与临时目录清理竞争。
        state.runtime.log.flush();
    }

    #[test]
    fn retention_preview_lists_delete_and_keep_items_and_credential_note() {
        let ctx = TestContext::new("preview", DbMode::File);
        let preview = retention_preview_for_state(ctx.state());
        assert_eq!(preview.data_dir, ctx.data_dir.to_string_lossy());
        assert_eq!(
            preview.will_delete,
            vec![
                "本地数据库（主机与分组）".to_string(),
                "本地日志".to_string(),
                "备份文件".to_string(),
                "未完成传输记录".to_string(),
                "已保存的密码（本机加密）".to_string(),
            ]
        );
        let keep = preview.will_keep.join("|");
        for expected in ["私钥", "SSH config", "远端", "runtime.marker"] {
            assert!(keep.contains(expected), "保留项应包含 {expected}: {keep}");
        }
        assert!(!keep.contains("OS 凭据"), "不再保留 OS 凭据: {keep}");
        let note = &preview.credential_note;
        assert!(
            note.contains("已保存的密码"),
            "应说明已保存密码会被删除: {note}"
        );
        assert!(note.contains("本机加密"));
        assert!(note.contains("不使用系统钥匙串"));
        assert!(note.contains("私钥"));
        assert!(note.contains("SSH config"));
        assert!(note.contains("远端"));
        assert!(note.contains("仅限本应用本地数据"));

        let json = serde_json::to_value(&preview).expect("序列化");
        for key in ["dataDir", "willDelete", "willKeep", "credentialNote"] {
            assert!(json.get(key).is_some(), "缺少字段 {key}: {json}");
        }
        // 预览不触碰磁盘：不创建、不删除任何文件。
        assert!(ctx.paths().db_path.exists());
    }

    #[test]
    fn delete_local_data_requires_exact_confirmation_and_deletes_nothing_on_reject() {
        let ctx = TestContext::new("delete-reject", DbMode::File);
        let state = ctx.state();
        insert_host(&state.db, "h-keep", "keep-me");
        state.runtime.record("test", "seeded", "ok");
        state.runtime.log.flush();
        let backup = create_backup_for_state(state).expect("创建备份");
        let backup_file = state.runtime.paths.backup_dir.join(&backup.name);
        assert!(backup_file.exists());
        let journal = state.runtime.paths.sftp_journal_path.clone();
        std::fs::write(&journal, b"[]").expect("写入未完成传输记录");

        for wrong in [
            "",
            "删除",
            "删除本地数据 ",
            " 删除本地数据",
            "DELETE",
            "确认删除本地数据",
        ] {
            let error = delete_data_for_state(state, wrong).expect_err("错误确认必须被拒绝");
            assert_eq!(error.code, "confirmation_required");
            assert!(!error.message.is_empty());
        }

        // 拒绝后：主机、数据库、日志、备份、journal 全部原样保留。
        assert_eq!(host_count(&state.db), 1);
        assert!(state.runtime.paths.db_path.exists());
        assert!(backup_file.exists());
        assert!(journal.exists());
        let log = log_text(state);
        assert!(log.contains("category=test result=seeded error_code=ok"));
        // 日志绝不记录用户的确认输入。
        assert!(!log.contains("删除本地数据"));
        assert!(!log.contains("DELETE"));
    }

    #[test]
    fn delete_local_data_removes_app_data_but_keeps_marker_credentials_and_external_files() {
        let ctx = TestContext::new("delete-ok", DbMode::File);
        let state = ctx.state();
        let paths = ctx.paths();
        insert_host(&state.db, "h-del", "will-be-deleted");
        state
            .remember_saved_password("h-del", "delete-test-pw")
            .expect("seed saved password");
        state.runtime.record("test", "seeded", "ok");
        state.runtime.log.flush();
        let backup = create_backup_for_state(state).expect("创建备份");
        let backup_file = paths.backup_dir.join(&backup.name);
        assert!(backup_file.exists());
        std::fs::write(&paths.sftp_journal_path, b"[]").expect("写入未完成传输记录");

        let marker_bytes =
            b"{\"pid\":1,\"version\":\"0.1.0\",\"started_at\":\"2026-12-23T03:04:05Z\"}";
        std::fs::write(&paths.marker_path, marker_bytes).expect("写入运行标记");

        // 应用数据目录内不属于删除清单的用户文件（非 auronex.log* / 非 backups/*.json）
        // 也必须保留：只有明确列举的本地数据会被删除。
        let log_extra = paths.log_dir.join("keep-me.txt");
        let backup_extra = paths.backup_dir.join("notes.txt");
        let data_extra = paths.data_dir.join("user-extra.txt");
        std::fs::write(&log_extra, b"user log note").expect("写日志目录内用户文件");
        std::fs::write(&backup_extra, b"user backup note").expect("写备份目录内用户文件");
        std::fs::write(&data_extra, b"user extra").expect("写数据目录内用户文件");

        // 数据目录之外的用户文件（模拟私钥、SSH config）不得被触碰。
        let external_dir = unique_temp_dir("delete-external");
        let key_path = external_dir.join("id_ed25519");
        let ssh_config_path = external_dir.join("config");
        std::fs::write(&key_path, b"PRIVATE KEY").expect("写私钥");
        std::fs::write(&ssh_config_path, b"Host *\n").expect("写 SSH config");

        let preview = retention_preview_for_state(state);
        let result = delete_data_for_state(state, DELETE_CONFIRMATION_PHRASE).expect("删除成功");
        assert_eq!(
            result.deleted, preview.will_delete,
            "实际删除项应与预览清单一致"
        );
        assert!(!result.incomplete, "全部删除成功时不应标记 incomplete");

        // 应用本地数据已删除 / 重建。
        assert!(state.runtime.db_available());
        assert_eq!(host_count(&state.db), 0, "应重建为空数据库");
        assert!(paths.db_path.exists(), "删除后应重建空数据库文件");
        assert!(!backup_file.exists(), "备份文件应被删除");
        assert!(!paths.sftp_journal_path.exists(), "未完成传输记录应被删除");
        assert!(list_backups(&paths.backup_dir).is_empty());
        state.runtime.log.flush();
        let log = log_text(state);
        assert!(
            log.contains("category=data result=deleted error_code=ok"),
            "应记录 data/deleted/ok: {log}"
        );
        assert!(
            !log.contains("category=test"),
            "旧日志应在删除后不存在: {log}"
        );

        // 清单之外的文件保留：日志目录/备份目录中的用户文件、数据目录内其它文件。
        assert_eq!(
            std::fs::read(&log_extra).expect("日志目录用户文件应保留"),
            b"user log note"
        );
        assert_eq!(
            std::fs::read(&backup_extra).expect("备份目录用户文件应保留"),
            b"user backup note"
        );
        assert_eq!(
            std::fs::read(&data_extra).expect("数据目录用户文件应保留"),
            b"user extra"
        );

        // 保留项：运行标记、外部私钥、SSH config。
        assert_eq!(
            std::fs::read(&paths.marker_path).expect("标记应保留"),
            marker_bytes
        );
        assert_eq!(
            std::fs::read(&key_path).expect("私钥应保留"),
            b"PRIVATE KEY"
        );
        assert_eq!(
            std::fs::read(&ssh_config_path).expect("SSH config 应保留"),
            b"Host *\n"
        );

        let _ = std::fs::remove_dir_all(&external_dir);
    }

    #[cfg(unix)]
    #[test]
    fn delete_local_data_failure_midway_keeps_database_state_consistent() {
        use std::os::unix::fs::PermissionsExt;
        let ctx = TestContext::new("delete-midway-fail", DbMode::File);
        let state = ctx.state();
        let paths = ctx.paths();
        insert_host(&state.db, "h-1", "gone-with-db");
        state.runtime.record("test", "seeded", "ok");
        state.runtime.log.flush();

        // 日志目录只读：日志无法删除，但其它类别继续删除、数据库主文件最后才删，
        // 结果如实标记 incomplete=true 并列出实际删除项（不会谎报全部成功或全部失败）。
        std::fs::set_permissions(&paths.log_dir, std::fs::Permissions::from_mode(0o555))
            .expect("日志目录设为只读");
        let result = delete_data_for_state(state, DELETE_CONFIRMATION_PHRASE);
        std::fs::set_permissions(&paths.log_dir, std::fs::Permissions::from_mode(0o755))
            .expect("恢复日志目录权限");

        if std::env::var("USER").as_deref() == Ok("root") {
            return;
        }
        let result = result.expect("部分删除仍应返回结果并如实标记 incomplete");
        assert!(result.incomplete, "日志未能删除时必须标记 incomplete");
        assert!(
            result
                .deleted
                .contains(&"本地数据库（主机与分组）".to_string()),
            "数据库主文件最后删除，不应被日志失败阻断: {:?}",
            result.deleted
        );
        assert!(!result.deleted.contains(&"本地日志".to_string()));
        assert!(
            paths.log_dir.join("auronex.log").is_file(),
            "只读目录中的日志应保留"
        );
        // 删除后状态必须一致：数据库可用、为空库，且不是"可用但占位"的假象。
        assert!(
            state.runtime.db_available(),
            "部分删除后数据库状态应保持一致"
        );
        assert!(ctx.db_path.exists(), "删除后应重建空数据库文件");
        assert_eq!(host_count(&state.db), 0);
        let inspection = inspect_database_for_state(state);
        assert_eq!(inspection.integrity, "ok");
    }

    #[test]
    fn delete_local_data_in_recovery_mode_rebuilds_empty_database() {
        let ctx = TestContext::new("delete-recovery", DbMode::Placeholder);
        let state = ctx.state();
        let paths = ctx.paths();
        state.runtime.record("test", "seeded", "ok");
        state.runtime.log.flush();
        state
            .remember_saved_password("h-cred", "delete-test-pw")
            .expect("seed saved password");
        // 恢复模式：损坏的数据库文件 + 备份 + 未完成传输记录 + 运行标记。
        std::fs::write(&ctx.db_path, b"corrupt-db-before-delete").expect("写入损坏库");
        std::fs::write(
            paths.backup_dir.join("auronex-backup-20990101-000000.json"),
            b"{}",
        )
        .expect("写入备份文件");
        std::fs::write(&paths.sftp_journal_path, b"[]").expect("写入未完成传输记录");
        std::fs::write(&paths.marker_path, b"marker-keep").expect("写入运行标记");
        assert!(!state.runtime.db_available());

        let preview = retention_preview_for_state(state);
        let result = delete_data_for_state(state, DELETE_CONFIRMATION_PHRASE)
            .expect("恢复模式下删除本地数据应成功");
        assert_eq!(
            result.deleted, preview.will_delete,
            "恢复模式下实际删除项应与预览一致"
        );
        assert!(!result.incomplete);
        // 删除后重建空库并标记可用，损坏文件不再存在。
        assert!(state.runtime.db_available());
        assert!(ctx.db_path.exists());
        assert_eq!(host_count(&state.db), 0);
        let inspection = inspect_database_for_state(state);
        assert_eq!(inspection.integrity, "ok");
        // 运行标记保留，旧日志清除后仅剩删除成功记录。
        assert_eq!(
            std::fs::read(&paths.marker_path).expect("标记应保留"),
            b"marker-keep"
        );
        let log = log_text(state);
        assert!(
            log.contains("category=data result=deleted error_code=ok"),
            "应记录 data/deleted/ok: {log}"
        );
        assert!(!log.contains("category=test"), "旧日志应被删除: {log}");
    }

    /// 构造"可打开但数据页损坏"的状态：schema 页完好（`Database::open` 成功、
    /// `check_compatible` 通过），仅 hosts 数据页被破坏（`integrity_check` 失败）。
    fn corrupt_openable_state(label: &str) -> (AppState, RuntimePaths, Vec<u8>) {
        let data_dir = unique_temp_dir(label);
        let paths = RuntimePaths::from_data_dir(data_dir);
        let _ = std::fs::create_dir_all(&paths.log_dir);
        let _ = std::fs::create_dir_all(&paths.backup_dir);
        let (root_page, page_size) = {
            let db = Database::open(&paths.db_path).expect("open healthy db");
            insert_host(&db, "h-old", "old");
            let root: i64 = db
                .conn()
                .query_row(
                    "SELECT rootpage FROM sqlite_master WHERE name = 'hosts'",
                    [],
                    |row| row.get(0),
                )
                .expect("hosts rootpage");
            let size: i64 = db
                .conn()
                .query_row("PRAGMA page_size", [], |row| row.get(0))
                .expect("page size");
            let _ = db.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
            (root, size)
        };
        remove_sqlite_sidecars(&paths.db_path);
        let mut bytes = std::fs::read(&paths.db_path).expect("read db file");
        let offset = ((root_page - 1) * page_size) as usize;
        let end = offset + page_size as usize;
        assert!(
            offset >= page_size as usize && end <= bytes.len(),
            "unexpected page layout: root={root_page} page_size={page_size} file_len={}",
            bytes.len()
        );
        for byte in &mut bytes[offset..end] {
            *byte = 0xFF;
        }
        std::fs::write(&paths.db_path, &bytes).expect("write corrupt db");
        let db =
            Arc::new(Database::open(&paths.db_path).expect("schema-readable corrupt db opens"));
        assert!(
            db.integrity_check().is_err(),
            "corrupted data page must fail integrity_check"
        );
        let log = LocalLog::start(paths.log_dir.clone(), LogPolicy::default());
        let runtime = Arc::new(AppRuntime::new(
            paths.clone(),
            log,
            StartupReport {
                db_available: true,
                ..StartupReport::default()
            },
        ));
        let ssh = Arc::new(SshManager::new(Arc::clone(&db), Arc::new(NullEventSink)));
        let sftp = Arc::new(SftpManager::new(Arc::clone(&db)));
        let state = AppState::new(db, ssh, sftp, runtime);
        (state, paths, bytes)
    }

    #[test]
    fn corrupt_but_openable_db_refuses_backup_and_recovers_via_preserved_original() {
        let (state, paths, corrupt_bytes) = corrupt_openable_state("corrupt-openable");
        // 正常模式检查入口现在能发现"可打开但数据页损坏"。
        assert_eq!(inspect_database_for_state(&state).integrity, "corrupt");
        // 创建备份前做完整性检查：拒绝且不产出备份。
        let error = create_backup_for_state(&state).expect_err("损坏库不应创建备份");
        assert_eq!(error.code, "database_integrity_failed");
        assert!(list_backups(&paths.backup_dir).is_empty());
        state.runtime.log.flush();
        assert!(log_text(&state)
            .contains("category=backup result=failed error_code=database_integrity_failed"));

        // 准备一份有效备份（来自独立的健康内存库）。
        let healthy = Database::open_in_memory().expect("healthy in-memory db");
        insert_host(&healthy, "h-restored", "restored");
        let backup = create_backup(&healthy, &paths.backup_dir, SystemTime::now())
            .expect("create valid backup");

        // 恢复：可用但完整性失败 → 释放句柄 → 保留原库为 pre-restore 副本 → 文件级恢复。
        let outcome = restore_backup_for_state(&state, &backup.name)
            .expect("corrupt-openable db should be recoverable from backup");
        assert_eq!(outcome.restored_hosts, 1);
        let preserved_name = outcome.preserved_original.expect("original db preserved");
        let preserved_path = paths.data_dir.join(&preserved_name);
        assert!(preserved_path.is_file(), "pre-restore 副本应存在");
        assert_eq!(
            std::fs::read(&preserved_path).expect("read preserved"),
            corrupt_bytes,
            "原损坏文件字节应完整保留在 pre-restore 副本"
        );
        assert!(state.runtime.db_available());
        assert_eq!(host_count(&state.db), 1);
        assert_eq!(
            host_name(&state.db, "h-restored").as_deref(),
            Some("restored")
        );
        assert_eq!(inspect_database_for_state(&state).integrity, "ok");
        assert_eq!(
            paths.db_path.file_name().and_then(|n| n.to_str()),
            Some("auronex.sqlite")
        );
        let _ = std::fs::remove_dir_all(&paths.data_dir);
    }

    #[test]
    fn failed_file_level_restore_reattaches_original_corrupt_db_and_reports_error() {
        let (state, paths, corrupt_bytes) = corrupt_openable_state("corrupt-restore-fail");
        // 内容无效但文件名合法的备份：在触碰原文件前即被拒绝。
        let bad_name = "auronex-backup-20990101-000000.json";
        std::fs::write(paths.backup_dir.join(bad_name), b"{}").expect("write invalid backup");

        let error = restore_backup_for_state(&state, bad_name)
            .expect_err("invalid backup content must be rejected");
        assert_eq!(error.code, "backup_invalid");
        state.runtime.log.flush();
        let log = log_text(&state);
        assert!(
            log.contains("category=recovery result=restore error_code=backup_invalid")
                || log
                    .contains("category=recovery result=restore error_code=backup_restore_failed"),
            "log: {log}"
        );

        // 失败后：原损坏文件仍在原路径（字节未变），未产生 pre-restore 副本，状态重新可用。
        assert_eq!(
            std::fs::read(&paths.db_path).expect("original db still present"),
            corrupt_bytes
        );
        assert!(state.runtime.db_available(), "原库可打开时应挂回并保持可用");
        assert_eq!(inspect_database_for_state(&state).integrity, "corrupt");
        let preserved: Vec<_> = std::fs::read_dir(&paths.data_dir)
            .expect("read data dir")
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .contains(".pre-restore-")
            })
            .collect();
        assert!(preserved.is_empty(), "校验失败不应产生 pre-restore 副本");
        let _ = std::fs::remove_dir_all(&paths.data_dir);
    }

    #[test]
    fn recovery_inspect_db_reports_missing_file_in_recovery_mode() {
        let ctx = TestContext::new("inspect-missing", DbMode::Placeholder);
        assert!(!ctx.db_path.exists());
        let inspection = inspect_database_for_state(ctx.state());
        assert!(!inspection.exists);
        assert!(inspection.size_bytes.is_none());
        assert_eq!(inspection.integrity, "missing");
        assert!(
            !ctx.state().runtime.db_available(),
            "只读检查不得改变数据库可用状态"
        );
        assert!(!ctx.db_path.exists(), "只读检查不得创建数据库文件");
    }

    #[test]
    fn recovery_inspect_db_available_returns_ok_without_modifying_rows() {
        let ctx = TestContext::new("inspect-ok", DbMode::File);
        let state = ctx.state();
        insert_host(&state.db, "h-1", "box");
        let inspection = inspect_database_for_state(state);
        assert!(inspection.exists);
        assert!(inspection.size_bytes.unwrap_or(0) > 0);
        assert_eq!(inspection.integrity, "ok");
        assert!(inspection.detail_code.is_none());
        // 只读检查不得修改数据。
        assert_eq!(host_count(&state.db), 1);
        assert_eq!(host_name(&state.db, "h-1").as_deref(), Some("box"));
    }

    #[test]
    fn recovery_inspect_db_unavailable_reads_corrupt_file_without_modifying_it() {
        let ctx = TestContext::new("inspect-corrupt", DbMode::Placeholder);
        let corrupt_bytes = b"this is definitely not a sqlite database file";
        std::fs::write(&ctx.db_path, corrupt_bytes).expect("写入损坏文件");
        let inspection = inspect_database_for_state(ctx.state());
        assert!(inspection.exists);
        assert_eq!(inspection.size_bytes, Some(corrupt_bytes.len() as u64));
        assert_eq!(inspection.integrity, "corrupt");
        assert!(inspection.detail_code.is_some());
        assert_eq!(
            std::fs::read(&ctx.db_path).expect("读取文件"),
            corrupt_bytes,
            "只读检查不得修改损坏的数据库文件"
        );
        // 恢复模式下状态仍为不可用。
        assert!(!ctx.state().runtime.db_available());
    }

    #[test]
    fn recovery_retry_fails_cleanly_for_corrupt_database_and_keeps_file() {
        let ctx = TestContext::new("retry-fail", DbMode::Placeholder);
        let corrupt_bytes = b"corrupt-db-bytes";
        std::fs::write(&ctx.db_path, corrupt_bytes).expect("写入损坏文件");
        let error = retry_database(ctx.state()).expect_err("损坏数据库重试必须失败");
        assert_eq!(error.code, "database_corrupt");
        assert!(!error.message.is_empty());
        assert!(!ctx.state().runtime.db_available());
        let snapshot = ctx.state().runtime.startup_snapshot();
        assert_eq!(
            snapshot.db_failure_code.as_deref(),
            Some("database_corrupt")
        );
        assert_eq!(
            std::fs::read(&ctx.db_path).expect("读取文件"),
            corrupt_bytes,
            "重试失败不得覆盖/删除原数据库文件"
        );
        let log = log_text(ctx.state());
        assert!(
            log.contains("category=recovery result=db_retry error_code=database_corrupt"),
            "应记录重试失败原因码: {log}"
        );
    }

    #[test]
    fn recovery_retry_succeeds_when_database_file_is_valid() {
        // 先创建有效数据库文件，再以"恢复模式"启动（模拟先前打开失败）。
        let data_dir = unique_temp_dir("retry-ok");
        let paths = RuntimePaths::from_data_dir(data_dir.clone());
        {
            let db = Database::open(&paths.db_path).expect("创建有效数据库");
            insert_host(&db, "h-1", "box");
        }
        let startup = StartupReport {
            db_available: false,
            db_failure_code: Some("database_busy".to_string()),
            ..StartupReport::default()
        };
        let ctx = TestContext::from_dir(data_dir, DbMode::Placeholder, startup);
        assert!(!ctx.state().runtime.db_available());

        let status = retry_database(ctx.state()).expect("有效数据库重试应成功");
        assert!(status.db.available);
        assert!(status.db.failure_code.is_none());
        assert!(ctx.state().runtime.db_available());
        assert_eq!(host_count(&ctx.state().db), 1, "重试成功后应能读到真实数据");
        assert_eq!(host_name(&ctx.state().db, "h-1").as_deref(), Some("box"));
        let log = log_text(ctx.state());
        assert!(
            log.contains("category=recovery result=db_retry error_code=ok"),
            "应记录重试成功: {log}"
        );
    }

    #[test]
    fn recovery_retry_is_noop_when_database_already_available() {
        let ctx = TestContext::new("retry-noop", DbMode::File);
        insert_host(&ctx.state().db, "h-1", "box");
        let status = retry_database(ctx.state()).expect("已可用时应直接返回状态");
        assert!(status.db.available);
        assert_eq!(host_count(&ctx.state().db), 1);
        // 已可用时不写 db_retry 日志（直接返回）。
        let log = log_text(ctx.state());
        assert!(!log.contains("db_retry"));
    }

    #[test]
    fn backup_create_requires_available_database() {
        let ctx = TestContext::new("backup-unavailable", DbMode::Placeholder);
        let error = create_backup_for_state(ctx.state()).expect_err("恢复模式下不得创建备份");
        assert_eq!(error.code, "db_unavailable");
        assert!(list_backups(&ctx.paths().backup_dir).is_empty());
        let log = log_text(ctx.state());
        assert!(
            !log.contains("category=backup"),
            "拒绝创建不应记录成功: {log}"
        );
    }

    #[test]
    fn backup_create_list_and_restore_round_trip_in_normal_mode() {
        let ctx = TestContext::new("backup-roundtrip", DbMode::File);
        let state = ctx.state();
        insert_host(&state.db, "h-1", "alpha");
        insert_host(&state.db, "h-2", "beta");

        let entry = create_backup_for_state(state).expect("创建备份");
        assert!(entry.name.starts_with("auronex-backup-"));
        assert!(entry.name.ends_with(".json"));
        assert!(entry.size_bytes > 0);
        let backup_file = state.runtime.paths.backup_dir.join(&entry.name);
        assert!(backup_file.exists());
        assert_eq!(
            list_backups(&state.runtime.paths.backup_dir),
            vec![entry.clone()]
        );
        let log = log_text(state);
        assert!(
            log.contains("category=backup result=created error_code=ok"),
            "应记录 backup/created/ok: {log}"
        );

        // 清空主机表后从备份恢复。
        state
            .db
            .conn()
            .execute("DELETE FROM hosts", [])
            .expect("清空主机");
        assert_eq!(host_count(&state.db), 0);
        let outcome = restore_backup_for_state(state, &entry.name).expect("恢复备份成功");
        assert_eq!(outcome.restored_hosts, 2);
        assert_eq!(host_count(&state.db), 2);
        assert_eq!(host_name(&state.db, "h-1").as_deref(), Some("alpha"));
        assert_eq!(host_name(&state.db, "h-2").as_deref(), Some("beta"));
        assert!(state.runtime.db_available());
        let log = log_text(state);
        assert!(
            log.contains("category=recovery result=restore error_code=ok"),
            "应记录 recovery/restore/ok: {log}"
        );
    }

    #[test]
    fn backup_restore_rejects_invalid_names_before_reading_or_writing() {
        let ctx = TestContext::new("backup-invalid-name", DbMode::File);
        let state = ctx.state();
        insert_host(&state.db, "h-1", "alpha");
        let long_name = format!("{}.json", "a".repeat(80));
        for bad in [
            "",
            "../evil.json",
            "..\\evil.json",
            "sub/dir.json",
            "not-a-backup.txt",
            "backup.json.bak",
            "a b.json",
            long_name.as_str(),
        ] {
            let error = restore_backup_for_state(state, bad).expect_err("非法备份名必须被拒绝");
            assert_eq!(error.code, "backup_invalid_name", "输入 {bad:?}");
            assert!(!error.message.is_empty());
        }
        // 未触碰主机数据。
        assert_eq!(host_count(&state.db), 1);
        // 无效备份名校验在正常模式/恢复模式都应先于恢复执行。
        let log = log_text(state);
        assert!(
            log.contains("category=recovery result=restore error_code=backup_invalid_name"),
            "应记录 backup_invalid_name: {log}"
        );
    }

    #[test]
    fn backup_restore_missing_backup_fails_without_destroying_data() {
        let ctx = TestContext::new("backup-missing", DbMode::File);
        let state = ctx.state();
        insert_host(&state.db, "h-1", "alpha");
        let error = restore_backup_for_state(state, "auronex-backup-20990101-000000.json")
            .expect_err("不存在的备份必须失败");
        assert_ne!(error.code, "ok");
        assert!(!error.message.is_empty());
        assert_eq!(host_count(&state.db), 1, "恢复失败不得破坏原数据");
        assert!(state.runtime.db_available());
        assert!(state.runtime.paths.db_path.exists());
    }

    #[test]
    fn backup_restore_in_recovery_mode_preserves_original_and_recovers_database() {
        // 准备：有效数据库 + 一个备份，然后把数据库文件替换为损坏内容。
        let data_dir = unique_temp_dir("backup-recovery");
        let paths = RuntimePaths::from_data_dir(data_dir.clone());
        std::fs::create_dir_all(&paths.backup_dir).expect("创建备份目录");
        let backup = {
            let db = Database::open(&paths.db_path).expect("创建有效数据库");
            insert_host(&db, "h-recovered", "recovered-box");
            create_backup(&db, &paths.backup_dir, SystemTime::now()).expect("创建备份")
        };
        remove_sqlite_sidecars(&paths.db_path);
        let corrupt_bytes = b"corrupt-database-before-restore";
        std::fs::write(&paths.db_path, corrupt_bytes).expect("写入损坏数据库");

        let startup = StartupReport {
            db_available: false,
            db_failure_code: Some("database_corrupt".to_string()),
            ..StartupReport::default()
        };
        let ctx = TestContext::from_dir(data_dir, DbMode::Placeholder, startup);
        assert!(!ctx.state().runtime.db_available());

        let outcome =
            restore_backup_for_state(ctx.state(), &backup.name).expect("恢复模式恢复成功");
        assert_eq!(outcome.restored_hosts, 1);
        assert!(ctx.state().runtime.db_available(), "恢复成功后数据库应可用");
        let snapshot = ctx.state().runtime.startup_snapshot();
        assert!(snapshot.db_available);
        assert!(snapshot.db_failure_code.is_none());
        assert_eq!(host_count(&ctx.state().db), 1);
        assert_eq!(
            host_name(&ctx.state().db, "h-recovered").as_deref(),
            Some("recovered-box")
        );

        // 原数据库文件被保留为 pre-restore 副本，内容未被覆盖。
        let entries: Vec<_> = std::fs::read_dir(&ctx.data_dir)
            .expect("读取数据目录")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        let preserved: Vec<_> = entries
            .iter()
            .filter(|path| {
                path.file_name()
                    .map(|name| {
                        name.to_string_lossy()
                            .starts_with("auronex.sqlite.pre-restore-")
                    })
                    .unwrap_or(false)
            })
            .collect();
        assert!(
            !preserved.is_empty(),
            "应保留 pre-restore 副本: {entries:?}"
        );
        let preserved_bytes = std::fs::read(preserved[0]).expect("读取 pre-restore 副本");
        assert_eq!(
            preserved_bytes, corrupt_bytes,
            "pre-restore 副本应保留原损坏内容"
        );
        assert!(
            outcome.preserved_original.is_some(),
            "RestoreOutcome.preservedOriginal 应给出保留副本标识"
        );

        // 恢复后的数据库可被只读检查判定为 ok。
        let inspection = inspect_database_for_state(ctx.state());
        assert_eq!(inspection.integrity, "ok");
        let log = log_text(ctx.state());
        assert!(
            log.contains("category=recovery result=restore error_code=ok"),
            "应记录恢复成功: {log}"
        );
    }

    #[test]
    fn backup_restore_in_recovery_mode_keeps_original_when_backup_is_invalid() {
        let data_dir = unique_temp_dir("backup-recovery-invalid");
        let paths = RuntimePaths::from_data_dir(data_dir.clone());
        std::fs::create_dir_all(&paths.backup_dir).expect("创建备份目录");
        let corrupt_bytes = b"corrupt-database-must-survive";
        std::fs::write(&paths.db_path, corrupt_bytes).expect("写入损坏数据库");
        // 无效备份内容（不是合法备份 JSON）。
        let bad_name = "auronex-backup-20990101-000000.json";
        std::fs::write(paths.backup_dir.join(bad_name), b"{\"not\":\"a backup\"}")
            .expect("写入无效备份");

        let startup = StartupReport {
            db_available: false,
            db_failure_code: Some("database_corrupt".to_string()),
            ..StartupReport::default()
        };
        let ctx = TestContext::from_dir(data_dir, DbMode::Placeholder, startup);

        let error = restore_backup_for_state(ctx.state(), bad_name).expect_err("无效备份必须失败");
        assert_ne!(error.code, "ok");
        assert!(!error.message.is_empty());
        assert!(!ctx.state().runtime.db_available());
        assert_eq!(
            std::fs::read(&ctx.db_path).expect("读取原数据库"),
            corrupt_bytes,
            "恢复失败时原数据库文件必须保留"
        );
        let snapshot = ctx.state().runtime.startup_snapshot();
        assert_eq!(
            snapshot.db_failure_code.as_deref(),
            Some("database_corrupt")
        );
        let log = log_text(ctx.state());
        assert!(
            log.contains("category=recovery result=restore"),
            "应记录恢复失败: {log}"
        );
    }

    #[test]
    fn open_external_url_rejects_non_whitelisted_urls_without_launching_browser() {
        let ctx = TestContext::new("external-reject", DbMode::File);
        let state = ctx.state();
        let launched = std::cell::Cell::new(false);
        let launch = |_url: &str| -> Result<(), &'static str> {
            launched.set(true);
            Ok(())
        };
        for bad in [
            "",
            "http://github.com/Wylnexus/auronex-remote-access-studio",
            "https://github.com.evil.com/Wylnexus/auronex-remote-access-studio",
            "https://github.com/Wylnexus/auronex-remote-access-studio?x=1",
            "https://github.com/Wylnexus/auronex-remote-access-studio/../../evil",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/../evil",
            "https://evil.example/secret-path",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            let error =
                open_external_url_with(state, bad, launch).expect_err("非法 URL 必须被拒绝");
            assert_eq!(error.code, "url_not_allowed", "输入 {bad:?}");
            assert!(!error.message.is_empty());
        }
        assert!(!launched.get(), "非法 URL 绝不能触发浏览器启动");
        let log = log_text(state);
        // 日志不记录完整 URL（包括拒绝的恶意 URL）。
        assert!(!log.contains("evil.example"), "日志不得包含 URL: {log}");
        assert!(!log.contains("secret-path"), "日志不得包含 URL 路径: {log}");
        assert!(!log.contains("github.com"), "日志不得包含 URL: {log}");
        assert!(log.contains("category=external_link result=rejected"));
        assert!(log.contains("error_code=host_not_allowed"));
    }

    #[test]
    fn open_external_url_launches_whitelisted_url_and_logs_only_code() {
        let ctx = TestContext::new("external-ok", DbMode::File);
        let state = ctx.state();
        for url in [
            "https://github.com/Wylnexus/auronex-remote-access-studio",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/v0.1.0",
        ] {
            let launched_url = std::cell::RefCell::new(None::<String>);
            let launch = |target: &str| -> Result<(), &'static str> {
                launched_url.replace(Some(target.to_string()));
                Ok(())
            };
            open_external_url_with(state, url, launch).expect("官方 URL 应允许打开");
            assert_eq!(launched_url.into_inner().as_deref(), Some(url));
        }
        let log = log_text(state);
        assert!(log.contains("category=external_link result=opened error_code=ok"));
        assert!(!log.contains("github.com"), "日志不得记录 URL: {log}");
        assert!(!log.contains("v0.1.0"), "日志不得记录 tag/URL 片段: {log}");
    }

    #[test]
    fn open_external_url_reports_launch_failure_and_logs_its_code() {
        let ctx = TestContext::new("external-fail", DbMode::File);
        let state = ctx.state();
        let failure = |_url: &str| -> Result<(), &'static str> { Err("browser_launch_failed") };
        let error = open_external_url_with(
            state,
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases",
            failure,
        )
        .expect_err("浏览器启动失败应返回错误");
        assert_eq!(error.code, "browser_launch_failed");
        assert!(!error.message.is_empty());
        let log = log_text(state);
        assert!(
            log.contains("category=external_link result=failed error_code=browser_launch_failed"),
            "应记录 failed 与 browser_launch_failed: {log}"
        );
        assert!(!log.contains("github.com"), "日志不得记录 URL: {log}");
    }

    #[test]
    fn app_command_error_serializes_camel_case_without_url_or_path() {
        let error = AppCommandError::new("url_not_allowed", "只允许官方链接");
        let json = serde_json::to_value(&error).expect("序列化");
        assert_eq!(json["code"], "url_not_allowed");
        assert_eq!(json["message"], "只允许官方链接");
        assert!(json.get("url").is_none());
    }
}
