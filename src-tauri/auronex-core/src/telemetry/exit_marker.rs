//! 运行异常退出标记（阶段 9 / RT-11-14）。
//!
//! 启动时在写当前 marker **之前**读取旧 marker：旧文件存在即说明上次运行
//! 没有走到正常退出清理路径（崩溃、强杀、断电），本次启动据此提示"上次
//! 未正常退出"。正常退出时由 `RunEvent::Exit` 调用 [`clear_marker`]。
//!
//! marker 文件 `<app data>/runtime.marker` 只保存三个安全字段：
//! `pid`、`version`、`started_at`（UTC ISO-8601）。不写入任何路径、凭据、
//! 终端输出或日志原文（SECURITY §8）。
//!
//! 写入采用"同目录临时文件 + 原子 rename"，Unix 权限 0600；文件存在但
//! 内容损坏/不可解析时仍按"上次异常退出"处理，并返回 `unknown` 信息。

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 标记文件名（位于应用数据目录下）。
pub const MARKER_FILE_NAME: &str = "runtime.marker";

/// marker 读取上限：正常内容不足 200 字节，超过该上限视作损坏，避免
/// 异常文件被整块读入内存。
const MAX_MARKER_BYTES: u64 = 4096;
const MAX_VERSION_LEN: usize = 128;
const MAX_STARTED_AT_LEN: usize = 64;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 一次运行的标记信息（仅安全字段）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitMarkerInfo {
    pub pid: u32,
    pub version: String,
    pub started_at: String,
}

impl ExitMarkerInfo {
    /// 本次运行的标记：进程号、应用版本、当前 UTC 时间。
    pub fn current() -> Self {
        ExitMarkerInfo {
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            started_at: now_utc_iso(),
        }
    }

    /// 转为启动恢复报告使用的安全信息（camelCase 序列化由 startup 模块负责）。
    pub fn to_abnormal_info(&self) -> crate::telemetry::startup::AbnormalExitInfo {
        crate::telemetry::startup::AbnormalExitInfo {
            marker_started_at: self.started_at.clone(),
            marker_version: self.version.clone(),
            marker_pid: self.pid,
        }
    }

    /// 文件存在但内容不可解析时的占位信息（对应 startup 文档中的
    /// 空时间 / "unknown" / pid 0）。
    fn unknown() -> Self {
        ExitMarkerInfo {
            pid: 0,
            version: "unknown".to_string(),
            started_at: String::new(),
        }
    }
}

/// marker 读写错误：只保留粗粒度 IO 原因，不携带完整路径或秘密。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkerError {
    Io(String),
}

impl std::fmt::Display for MarkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MarkerError::Io(reason) => write!(f, "exit marker io error: {reason}"),
        }
    }
}

impl std::error::Error for MarkerError {}

/// marker 文件的持久化结构：仅 `pid` / `version` / `started_at` 三字段。
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarkerDocument {
    pid: u32,
    version: String,
    /// 写入固定使用 `started_at`；读取时兼容驼峰别名（前端/报告字段为
    /// `markerStartedAt`，避免跨版本手工写入的 marker 被误判为损坏）。
    #[serde(alias = "startedAt")]
    started_at: String,
}

/// 读取旧 marker：
/// - 文件不存在 → `None`（上次正常退出或首次启动）；
/// - 文件存在且内容合法 → `Some(info)`；
/// - 文件存在但为空/损坏/不可读/字段异常 → `Some(unknown)`（仍按异常退出提示）。
pub fn read_marker(marker_path: &Path) -> Option<ExitMarkerInfo> {
    let metadata = match std::fs::metadata(marker_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(_) => return Some(ExitMarkerInfo::unknown()),
    };
    if !metadata.is_file() || metadata.len() > MAX_MARKER_BYTES {
        return Some(ExitMarkerInfo::unknown());
    }
    let bytes = match std::fs::read(marker_path) {
        Ok(bytes) => bytes,
        Err(_) => return Some(ExitMarkerInfo::unknown()),
    };
    if bytes.len() as u64 > MAX_MARKER_BYTES {
        return Some(ExitMarkerInfo::unknown());
    }
    match serde_json::from_slice::<MarkerDocument>(&bytes) {
        Ok(document)
            if document.version.len() <= MAX_VERSION_LEN
                && document.started_at.len() <= MAX_STARTED_AT_LEN =>
        {
            Some(ExitMarkerInfo {
                pid: document.pid,
                version: document.version,
                started_at: document.started_at,
            })
        }
        _ => Some(ExitMarkerInfo::unknown()),
    }
}

/// 原子写入当前 marker（同目录 tmp + rename，Unix 0600）。
pub fn write_marker(marker_path: &Path, info: &ExitMarkerInfo) -> Result<(), MarkerError> {
    let document = MarkerDocument {
        pid: info.pid,
        version: info.version.clone(),
        started_at: info.started_at.clone(),
    };
    let bytes = serde_json::to_vec(&document)
        .map_err(|_| MarkerError::Io("serialize_failed".to_string()))?;
    if bytes.len() as u64 > MAX_MARKER_BYTES {
        return Err(MarkerError::Io("marker_too_large".to_string()));
    }
    atomic_write_private(marker_path, &bytes)
}

/// 正常退出清除 marker；文件不存在视为成功。
pub fn clear_marker(marker_path: &Path) -> Result<(), MarkerError> {
    match std::fs::remove_file(marker_path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(&error)),
    }
}

/// 启动时调用：先读取旧 marker（存在即上次异常退出），再原子写入本次
/// marker；返回旧 marker（若有）。
///
/// 先读后写保证本次启动不会覆盖掉上次异常退出的证据；若旧 marker 存在
/// 但写入当前 marker 失败，返回错误，调用方仍应提示异常退出（旧文件未被
/// 本次写入破坏）。
pub fn detect_and_mark(
    marker_path: &Path,
    info: &ExitMarkerInfo,
) -> Result<Option<ExitMarkerInfo>, MarkerError> {
    let previous = read_marker(marker_path);
    write_marker(marker_path, info)?;
    Ok(previous)
}

/// 当前 UTC 时间，格式 `YYYY-MM-DDTHH:MM:SSZ`（手写 UTC 转换，不引入时间依赖）。
pub fn now_utc_iso() -> String {
    format_utc_iso(SystemTime::now())
}

/// 把 [`SystemTime`] 格式化为 UTC ISO-8601（秒精度），供 marker、备份名与
/// 备份列表的 `createdAt` 复用。纪元前时间向下取整到秒。
pub fn format_utc_iso(time: SystemTime) -> String {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_secs() as i64,
        Err(error) => {
            let elapsed = error.duration();
            let whole = elapsed.as_secs() as i64;
            if elapsed.subsec_nanos() > 0 {
                -whole - 1
            } else {
                -whole
            }
        }
    };
    format_utc_iso_from_secs(seconds)
}

/// 由 Unix 秒（可负）格式化 UTC ISO-8601；与 [`format_utc_iso`] 共用。
fn format_utc_iso_from_secs(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = second_of_day / 3_600;
    let minute = (second_of_day % 3_600) / 60;
    let second = second_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant 的 civil-from-days 算法：Unix 纪元天数 → (年, 月, 日)。
/// 覆盖闰年规则（4 年一闰、100 年不闰、400 年再闰）与 1970 年之前的日期。
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = (z - era * 146_097) as u64; // [0, 146096]
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn io_error(error: &std::io::Error) -> MarkerError {
    // 只保留 ErrorKind，避免把完整用户路径写进错误信息。
    MarkerError::Io(format!("{:?}", error.kind()))
}

/// 同目录临时文件路径；包含 pid 与进程内原子计数，避免并发/残留冲突。
fn temp_sibling(target: &Path) -> Result<PathBuf, MarkerError> {
    let file_name = target
        .file_name()
        .ok_or_else(|| MarkerError::Io("InvalidInput".to_string()))?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let unique = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(parent.join(format!(
        "{}.tmp-{}-{}",
        file_name.to_string_lossy(),
        std::process::id(),
        unique
    )))
}

/// 写入临时文件（0600）→ sync → rename；失败时清理临时文件。
fn atomic_write_private(target: &Path, bytes: &[u8]) -> Result<(), MarkerError> {
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|error| io_error(&error))?;
    }
    let temp = temp_sibling(target)?;
    let result = write_temp_and_rename(&temp, target, bytes);
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn write_temp_and_rename(temp: &Path, target: &Path, bytes: &[u8]) -> Result<(), MarkerError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(temp).map_err(|error| io_error(&error))?;
    file.write_all(bytes).map_err(|error| io_error(&error))?;
    file.sync_all().map_err(|error| io_error(&error))?;
    drop(file);
    std::fs::rename(temp, target).map_err(|error| io_error(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let unique = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-exit-marker-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn info(pid: u32, version: &str, started_at: &str) -> ExitMarkerInfo {
        ExitMarkerInfo {
            pid,
            version: version.to_string(),
            started_at: started_at.to_string(),
        }
    }

    #[test]
    fn utc_format_matches_known_timestamps() {
        let cases: &[(i64, &str)] = &[
            (0, "1970-01-01T00:00:00Z"),
            (-1, "1969-12-31T23:59:59Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_709_251_199, "2024-02-29T23:59:59Z"),
            (1_709_251_200, "2024-03-01T00:00:00Z"),
            (1_677_628_799, "2023-02-28T23:59:59Z"),
            (1_797_995_045, "2026-12-23T03:04:05Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
            (-2_203_891_200, "1900-03-01T00:00:00Z"),
            (2_147_483_648, "2038-01-19T03:14:08Z"),
        ];
        for (seconds, expected) in cases {
            assert_eq!(
                format_utc_iso_from_secs(*seconds),
                *expected,
                "unix seconds {seconds}"
            );
        }
    }

    #[test]
    fn system_time_conversion_handles_epoch_and_pre_epoch() {
        assert_eq!(format_utc_iso(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        let plus = UNIX_EPOCH + std::time::Duration::from_secs(1_797_995_045);
        assert_eq!(format_utc_iso(plus), "2026-12-23T03:04:05Z");
        // 纪元前 1 秒与纪元前 0.5 秒都向下取整到 1969-12-31T23:59:59Z。
        let minus_one = UNIX_EPOCH - std::time::Duration::from_secs(1);
        assert_eq!(format_utc_iso(minus_one), "1969-12-31T23:59:59Z");
        let minus_half = UNIX_EPOCH - std::time::Duration::from_millis(500);
        assert_eq!(format_utc_iso(minus_half), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn now_utc_iso_has_fixed_iso_shape() {
        let now = now_utc_iso();
        let bytes = now.as_bytes();
        assert_eq!(bytes.len(), 20, "got {now}");
        assert!(bytes[..4].iter().all(u8::is_ascii_digit), "got {now}");
        assert_eq!(bytes[4], b'-');
        assert_eq!(bytes[7], b'-');
        assert_eq!(bytes[10], b'T');
        assert_eq!(bytes[13], b':');
        assert_eq!(bytes[16], b':');
        assert_eq!(bytes[19], b'Z');
        // 当前年份应 >= 2024（阶段 9 实现时间），且月/日/时/分/秒范围合法。
        let year: i32 = now[..4].parse().expect("year");
        assert!(year >= 2024, "got {now}");
        let month: u32 = now[5..7].parse().expect("month");
        let day: u32 = now[8..10].parse().expect("day");
        let hour: u32 = now[11..13].parse().expect("hour");
        let minute: u32 = now[14..16].parse().expect("minute");
        let second: u32 = now[17..19].parse().expect("second");
        assert!((1..=12).contains(&month), "got {now}");
        assert!((1..=31).contains(&day), "got {now}");
        assert!(hour < 24 && minute < 60 && second < 60, "got {now}");
    }

    #[test]
    fn current_marker_carries_process_identity_and_version() {
        let current = ExitMarkerInfo::current();
        assert_eq!(current.pid, std::process::id());
        assert_eq!(current.version, env!("CARGO_PKG_VERSION"));
        assert!(current.started_at.ends_with('Z'));
        let abnormal = current.to_abnormal_info();
        assert_eq!(abnormal.marker_pid, current.pid);
        assert_eq!(abnormal.marker_version, current.version);
        assert_eq!(abnormal.marker_started_at, current.started_at);
    }

    #[test]
    fn write_and_read_roundtrip_contains_only_safe_fields() {
        let dir = temp_dir("roundtrip");
        let path = dir.join(MARKER_FILE_NAME);
        let original = info(4242, "0.1.0", "2026-12-23T03:04:05Z");
        write_marker(&path, &original).expect("write marker");
        assert_eq!(read_marker(&path), Some(original.clone()));

        let raw = std::fs::read_to_string(&path).expect("read marker");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("marker json");
        let object = value.as_object().expect("marker object");
        assert_eq!(object.len(), 3, "only three safe fields: {raw}");
        assert_eq!(value["pid"], 4242);
        assert_eq!(value["version"], "0.1.0");
        assert_eq!(value["started_at"], "2026-12-23T03:04:05Z");
        assert!(!raw.contains("password"));
        assert!(!raw.contains("secret"));
        assert!(!raw.contains("/Users/"));
        assert!(!raw.contains(&dir.to_string_lossy().to_string()));

        // 临时文件已 rename，不残留在目录中。
        let entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(entries.len(), 1, "only marker remains: {entries:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn marker_file_is_owner_only_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        let path = dir.join(MARKER_FILE_NAME);
        write_marker(&path, &info(1, "0.1.0", "2026-12-23T03:04:05Z")).expect("write");
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "marker must be private to the current user");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn first_run_returns_none_and_writes_current_marker() {
        let dir = temp_dir("first-run");
        let path = dir.join(MARKER_FILE_NAME);
        let current = info(7, "0.1.0", "2026-12-23T03:04:05Z");
        let previous = detect_and_mark(&path, &current).expect("detect and mark");
        assert!(previous.is_none(), "no previous marker on first run");
        assert_eq!(read_marker(&path), Some(current));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_marker_means_abnormal_exit_and_is_replaced_with_current() {
        let dir = temp_dir("abnormal");
        let path = dir.join(MARKER_FILE_NAME);
        let previous = info(111, "0.1.0", "2026-12-23T03:04:05Z");
        write_marker(&path, &previous).expect("write previous");
        let current = info(222, "0.1.1", "2026-12-23T04:00:00Z");
        let detected = detect_and_mark(&path, &current).expect("detect and mark");
        assert_eq!(detected, Some(previous), "previous marker must be reported");
        assert_eq!(read_marker(&path), Some(current), "current marker written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_marker_is_reported_as_unknown_abnormal_exit() {
        let dir = temp_dir("corrupt");
        let path = dir.join(MARKER_FILE_NAME);
        std::fs::write(&path, b"{not valid json").expect("write corrupt marker");
        let detected = read_marker(&path).expect("file exists => abnormal");
        assert_eq!(detected.pid, 0);
        assert_eq!(detected.version, "unknown");
        assert!(detected.started_at.is_empty());
        let abnormal = detected.to_abnormal_info();
        assert_eq!(abnormal.marker_pid, 0);
        assert_eq!(abnormal.marker_version, "unknown");
        assert_eq!(abnormal.marker_started_at, "");

        // detect_and_mark 仍返回 unknown，并写入当前 marker。
        let current = info(9, "0.1.0", "2026-12-23T05:00:00Z");
        let previous = detect_and_mark(&path, &current).expect("detect and mark");
        assert_eq!(
            previous,
            Some(info(0, "unknown", "")),
            "corrupt marker => unknown info, still treated as abnormal"
        );
        assert_eq!(read_marker(&path), Some(current));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_and_unknown_field_markers_are_unknown() {
        let dir = temp_dir("weird");
        let path = dir.join(MARKER_FILE_NAME);
        for content in [
            "",
            "[]",
            "{}",
            r#"{"pid":1,"version":"0.1.0","started_at":"2026-12-23T03:04:05Z","extra":1}"#,
            r#"{"pid":"not-a-number","version":"0.1.0","started_at":"2026-12-23T03:04:05Z"}"#,
        ] {
            std::fs::write(&path, content).expect("write");
            assert_eq!(
                read_marker(&path),
                Some(info(0, "unknown", "")),
                "content {content:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn marker_reader_accepts_camel_case_started_at_alias() {
        let dir = temp_dir("alias");
        let path = dir.join(MARKER_FILE_NAME);
        std::fs::write(
            &path,
            r#"{"pid":5,"version":"0.1.0","startedAt":"2026-12-23T03:04:05Z"}"#,
        )
        .expect("write alias marker");
        assert_eq!(
            read_marker(&path),
            Some(info(5, "0.1.0", "2026-12-23T03:04:05Z"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn normal_exit_clears_marker_and_missing_file_is_ok() {
        let dir = temp_dir("clear");
        let path = dir.join(MARKER_FILE_NAME);
        write_marker(&path, &info(1, "0.1.0", "2026-12-23T03:04:05Z")).expect("write");
        clear_marker(&path).expect("clear existing");
        assert!(read_marker(&path).is_none(), "cleared marker is gone");
        clear_marker(&path).expect("clearing missing marker is success");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writer_creates_missing_parent_directories() {
        let dir = temp_dir("nested");
        let path = dir.join("nested").join("data").join(MARKER_FILE_NAME);
        write_marker(&path, &info(1, "0.1.0", "2026-12-23T03:04:05Z")).expect("write");
        assert!(read_marker(&path).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_failure_is_reported_without_leaking_paths() {
        let dir = temp_dir("blocked");
        // 以普通文件占住父路径：创建目录会失败。
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"x").expect("write blocker");
        let path = blocker.join(MARKER_FILE_NAME);
        let error = write_marker(&path, &info(1, "0.1.0", "2026-12-23T03:04:05Z"))
            .expect_err("write under file must fail");
        let text = error.to_string();
        assert!(
            !text.contains(&dir.to_string_lossy().to_string()),
            "error must not embed path: {text}"
        );
        assert!(
            !text.contains("blocker"),
            "error must not embed path: {text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaced_marker_keeps_only_current_content() {
        let dir = temp_dir("replace");
        let path = dir.join(MARKER_FILE_NAME);
        let first = info(1, "0.1.0", "2026-12-23T03:04:05Z");
        let second = info(2, "0.1.0", "2026-12-23T03:04:06Z");
        write_marker(&path, &first).expect("first");
        write_marker(&path, &second).expect("second");
        assert_eq!(read_marker(&path), Some(second));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
