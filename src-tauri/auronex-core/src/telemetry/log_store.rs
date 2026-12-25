//! 本地错误日志文件存储（阶段 9 / RT-11-17、RT-11-18、RT-11-20）。
//!
//! - 日志仅保存在 `<app data>/logs/auronex.log`，只写字段白名单行
//!   （[`crate::telemetry::local_log::format_entry`]，脱敏在写入前完成）；
//! - 单文件达到上限前轮转（`auronex.log.1` 最新，依次向后），轮转数量有上限；
//! - 总量上限：优先删除最旧轮转日志；仍超限时截断 active，只保留最新完整行；
//! - 默认保留 7 天（PRD 已确认）；单文件 1 MiB / 3 个轮转 / 总量 8 MiB 为
//!   Q-13 候选值，确认后只改本模块常量；
//! - 低磁盘/写入失败：先清理旧轮转日志后重试一次，仍失败即丢弃并返回
//!   `false`，绝不 panic、绝不阻塞 SSH/SFTP；
//! - [`LocalLog`] 通过有界队列（容量 256）与后台线程写盘，调用方不等待；
//!   队列满或线程不可用时 `record` 立即返回 `false`。
//!
//! 日志目录中只管理本模块自己的文件名（`auronex.log` 与 `auronex.log.N`）；
//! 清除日志也只删除 `auronex.log*`，不触碰其它文件。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime};

use serde::Serialize;

use super::exit_marker::now_utc_iso;
use super::local_log::{format_entry, LogEntry};

/// 日志默认保留天数（PRD §11 已确认 7 天）。
pub const CANDIDATE_LOG_MAX_DAYS: u64 = 7;
/// 单文件轮转阈值（Q-13 候选待确认，1 MiB）。
pub const CANDIDATE_LOG_MAX_FILE_BYTES: u64 = 1_048_576;
/// 日志总量上限（Q-13 候选待确认，8 MiB）。
pub const CANDIDATE_LOG_MAX_TOTAL_BYTES: u64 = 8_388_608;
/// 轮转文件保留数量（Q-13 候选待确认，3 个）。
pub const CANDIDATE_LOG_MAX_ROTATED_FILES: usize = 3;
/// active 日志文件名；轮转文件为 `auronex.log.1`、`auronex.log.2` …
pub const LOG_FILE_NAME: &str = "auronex.log";
/// 视图单次返回的最大字节数（候选值，避免 UI 一次读入过多内容）。
pub const MAX_VIEW_BYTES: usize = 65_536;
/// 视图单次返回的最大行数（候选值）。
pub const MAX_VIEW_LINES: usize = 300;
/// 后台日志队列容量（有界，满则丢弃）。
pub const LOG_CHANNEL_CAPACITY: usize = 256;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 日志保留/轮转/总量策略。默认值见各 `CANDIDATE_*` 常量（Q-13 待确认）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogPolicy {
    pub max_days: u64,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_rotated_files: usize,
}

impl Default for LogPolicy {
    fn default() -> Self {
        LogPolicy {
            max_days: CANDIDATE_LOG_MAX_DAYS,
            max_file_bytes: CANDIDATE_LOG_MAX_FILE_BYTES,
            max_total_bytes: CANDIDATE_LOG_MAX_TOTAL_BYTES,
            max_rotated_files: CANDIDATE_LOG_MAX_ROTATED_FILES,
        }
    }
}

/// 错误日志视图（序列化为前端 `LogView`：`lines` / `truncated` / `totalBytes`）。
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogView {
    /// 旧 → 新排列的日志行（仅最后 `MAX_VIEW_BYTES` / `MAX_VIEW_LINES`）。
    pub lines: Vec<String>,
    /// 是否因字节或行数上限只显示了最近部分。
    pub truncated: bool,
    /// 磁盘上全部受管日志文件的总字节数（未截断前）。
    pub total_bytes: u64,
}

/// 文件日志存储（同步 API，可独立测试；后台线程封装见 [`LocalLog`]）。
pub struct LogStore {
    dir: PathBuf,
    policy: LogPolicy,
}

impl LogStore {
    /// 创建存储句柄；目录按需在写入/维护时创建，不在此处做 IO。
    pub fn new(dir: PathBuf, policy: LogPolicy) -> Self {
        LogStore { dir, policy }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn policy(&self) -> LogPolicy {
        self.policy
    }

    /// 追加一条白名单日志；任何 IO 失败返回 `false`，绝不 panic。
    pub fn record(&self, entry: &LogEntry) -> bool {
        self.record_at(entry, SystemTime::now())
    }

    /// 与 [`LogStore::record`] 相同，但用调用方提供的 `now` 做保留期/总量判断
    /// 注入时钟（测试可控时间）。
    ///
    /// 注意：与契约中 `record` 的步骤一致，记录路径只做轮转、追加与总量上限；
    /// 基于 mtime 的 7 天保留由 [`LogStore::maintenance_at`] 负责，生产环境的
    /// [`LocalLog`] worker 会在每次写入前以真实当前时间执行一次保留期清理。
    /// 因此本方法不会因为传入未来时间而误删刚写入/仍应保留的日志，便于测试
    /// 分别控制"写入/轮转"与"保留期"两条路径。
    pub fn record_at(&self, entry: &LogEntry, now: SystemTime) -> bool {
        // 保留注入时钟参数以固定签名；时间相关清理在 maintenance_at 中完成。
        let _ = now;
        let mut line = format_entry(entry);
        line.push('\n');
        let bytes = line.as_bytes();

        if fs::create_dir_all(&self.dir).is_err() {
            return false;
        }

        let active = self.active_path();
        let active_size = match fs::metadata(&active) {
            Ok(metadata) if metadata.is_file() => metadata.len(),
            _ => 0,
        };
        // 写前轮转：若当前文件再写入本行会超过单文件上限（或当前已超限），
        // 先轮转再用新的 active 写入；单行本身超过上限时只保留该行并依赖
        // 下一次写入/总量上限处理。
        if active_size > 0
            && active_size.saturating_add(bytes.len() as u64) > self.policy.max_file_bytes
        {
            self.rotate();
        }

        if self.append_line(&active, bytes) {
            self.enforce_total_cap();
            return true;
        }

        // 写入失败（如磁盘满）：优先清理最旧的轮转日志，再重试一次；
        // 仍失败则丢弃本条（返回 false），绝不 panic。
        self.prune_rotated_logs();
        if self.append_line(&active, bytes) {
            self.enforce_total_cap();
            true
        } else {
            false
        }
    }

    /// 执行保留期（7 天）、轮转数量与总量上限清理；失败静默。
    pub fn maintenance(&self) {
        self.maintenance_at(SystemTime::now());
    }

    /// 与 [`LogStore::maintenance`] 相同，但使用调用方提供的 `now`（测试可控时间）。
    pub fn maintenance_at(&self, now: SystemTime) {
        // 1) 7 天保留：按 mtime 删除过期的 active 与轮转文件（仅本模块文件）。
        let max_age = Duration::from_secs(self.policy.max_days.saturating_mul(86_400));
        let (rotated, active_exists) = self.list_managed();
        let mut candidates: Vec<PathBuf> = rotated.into_iter().map(|(_, path)| path).collect();
        if active_exists {
            candidates.push(self.active_path());
        }
        for path in candidates {
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            let Ok(modified) = metadata.modified() else {
                continue;
            };
            let expired = now
                .duration_since(modified)
                .map(|age| age > max_age)
                .unwrap_or(false);
            if expired {
                let _ = fs::remove_file(&path);
            }
        }

        // 2) 轮转数量上限：索引大于 max_rotated_files 的旧轮转直接删除。
        let max_rotated = self.policy.max_rotated_files;
        for (index, path) in self.rotated_files_oldest_first() {
            if index > max_rotated {
                let _ = fs::remove_file(&path);
            }
        }

        // 3) 总量上限：优先删最旧轮转；仍超则截断 active 保留最新。
        self.enforce_total_cap();
    }

    /// 读取日志视图：按时间从旧到新，只返回最后 `MAX_VIEW_BYTES` 字节与
    /// `MAX_VIEW_LINES` 行；读取失败返回空视图。
    pub fn read_view(&self) -> LogView {
        let (rotated, active_exists) = self.list_managed();
        let mut files: Vec<PathBuf> = rotated.into_iter().map(|(_, path)| path).collect();
        if active_exists {
            files.push(self.active_path());
        }
        if files.is_empty() {
            return LogView::default();
        }
        let total = self.total_bytes();
        if total == 0 {
            return LogView {
                lines: Vec::new(),
                truncated: false,
                total_bytes: 0,
            };
        }

        // 从最新文件向前按剩余字节预算读取；(data, 是否从行首开始)。
        let mut chunks: Vec<(Vec<u8>, bool)> = Vec::new();
        let mut remaining = MAX_VIEW_BYTES;
        let mut read_failed = false;
        for path in files.iter().rev() {
            if remaining == 0 {
                break;
            }
            let Ok(metadata) = fs::metadata(path) else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let len = metadata.len();
            if len == 0 {
                continue;
            }
            let take = len.min(remaining as u64) as usize;
            let start = len - take as u64;
            let mut file = match File::open(path) {
                Ok(file) => file,
                Err(_) => {
                    read_failed = true;
                    continue;
                }
            };
            // 多读 1 字节用于判断 start 是否正好落在行首（前一字节为 '\n'）。
            let seek_to = if start > 0 { start - 1 } else { 0 };
            if file.seek(SeekFrom::Start(seek_to)).is_err() {
                read_failed = true;
                continue;
            }
            let to_read = len - seek_to;
            let mut buffer = Vec::with_capacity(to_read as usize);
            if file.take(to_read).read_to_end(&mut buffer).is_err() {
                read_failed = true;
                continue;
            }
            let (starts_at_line_boundary, data) = if start > 0 {
                let boundary = buffer.first() == Some(&b'\n');
                (boundary, buffer[1..].to_vec())
            } else {
                (true, buffer)
            };
            chunks.push((data, starts_at_line_boundary));
            remaining -= take;
        }

        if chunks.is_empty() {
            if read_failed {
                return LogView::default();
            }
            return LogView {
                lines: Vec::new(),
                truncated: false,
                total_bytes: total,
            };
        }

        // 拼成 旧 → 新。
        let mut data: Vec<u8> = Vec::new();
        let mut oldest_boundary = true;
        for (index, (chunk, boundary)) in chunks.iter().rev().enumerate() {
            if index == 0 {
                oldest_boundary = *boundary;
            }
            data.extend_from_slice(chunk);
        }
        // 字节截断可能从一行中间开始：丢弃首个不完整行，保证只展示完整行。
        if !oldest_boundary {
            match data.iter().position(|&byte| byte == b'\n') {
                Some(position) => {
                    data.drain(..=position);
                }
                None => data.clear(),
            }
        }

        let text = String::from_utf8_lossy(&data);
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let mut truncated = data.len() as u64 != total;
        if lines.len() > MAX_VIEW_LINES {
            let drop_count = lines.len() - MAX_VIEW_LINES;
            lines.drain(..drop_count);
            truncated = true;
        }
        LogView {
            lines,
            truncated,
            total_bytes: total,
        }
    }

    /// 仅删除日志目录中的 `auronex.log*` 文件，返回成功删除的文件数；
    /// 不删除子目录或其它任何文件。
    pub fn clear(&self) -> usize {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return 0;
        };
        let mut deleted = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !is_log_glob_name(name) {
                continue;
            }
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            if fs::remove_file(entry.path()).is_ok() {
                deleted += 1;
            }
        }
        deleted
    }

    /// 受管日志文件（active + 轮转）总字节数。
    pub fn total_bytes(&self) -> u64 {
        let (rotated, active_exists) = self.list_managed();
        let mut total = 0u64;
        if active_exists {
            total = total.saturating_add(
                fs::metadata(self.active_path())
                    .map(|metadata| metadata.len())
                    .unwrap_or(0),
            );
        }
        for (_, path) in rotated {
            total = total.saturating_add(
                fs::metadata(&path)
                    .map(|metadata| metadata.len())
                    .unwrap_or(0),
            );
        }
        total
    }

    fn active_path(&self) -> PathBuf {
        self.dir.join(LOG_FILE_NAME)
    }

    fn rotated_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{}.{}", LOG_FILE_NAME, index))
    }

    /// 列出受管文件：`(rotated 旧→新, active 是否存在)`。
    /// 只识别普通文件 `auronex.log` 与 `auronex.log.N`（N 为无前导零的正整数）。
    fn list_managed(&self) -> (Vec<(usize, PathBuf)>, bool) {
        let mut rotated: Vec<(usize, PathBuf)> = Vec::new();
        let mut active_exists = false;
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return (rotated, false);
        };
        for entry in entries.flatten() {
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name == LOG_FILE_NAME {
                active_exists = true;
            } else if let Some(index) = parse_rotated_index(name) {
                rotated.push((index, entry.path()));
            }
        }
        // 索引越大越旧：.3 → .2 → .1 → active。
        rotated.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
        (rotated, active_exists)
    }

    fn rotated_files_oldest_first(&self) -> Vec<(usize, PathBuf)> {
        self.list_managed().0
    }

    fn append_line(&self, active: &Path, bytes: &[u8]) -> bool {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(active) {
            Ok(mut file) => file.write_all(bytes).is_ok(),
            Err(_) => false,
        }
    }

    /// 轮转：删除超出保留窗口的旧轮转，把现有轮转向后移动，再把 active 移为 `.1`。
    fn rotate(&self) {
        let active = self.active_path();
        if !active.is_file() {
            return;
        }
        let max_rotated = self.policy.max_rotated_files;
        if max_rotated == 0 {
            // 不保留任何轮转：直接丢弃旧 active 内容。
            let _ = fs::remove_file(&active);
            return;
        }
        let mut indices: Vec<usize> = self
            .rotated_files_oldest_first()
            .into_iter()
            .map(|(index, _)| index)
            .collect();
        indices.sort_unstable();
        // 旧 → 新删除被挤出的轮转（index >= max 的旧文件）。
        for index in indices.iter().rev() {
            if *index >= max_rotated {
                let _ = fs::remove_file(self.rotated_path(*index));
            }
        }
        // 保留窗口内的轮转从大到小依次后移，避免覆盖。
        for index in indices.iter().rev().filter(|index| **index < max_rotated) {
            let _ = fs::rename(self.rotated_path(*index), self.rotated_path(index + 1));
        }
        let _ = fs::rename(&active, self.rotated_path(1));
    }

    /// 清理全部轮转文件（低磁盘重试前调用；返回删除数量）。
    fn prune_rotated_logs(&self) -> usize {
        let mut removed = 0;
        for (_, path) in self.rotated_files_oldest_first() {
            if fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        removed
    }

    /// 执行总量上限：优先删最旧轮转；仍超则截断 active 保留最新完整行。
    fn enforce_total_cap(&self) {
        let max_total = self.policy.max_total_bytes;
        for (_, oldest) in self.rotated_files_oldest_first() {
            if self.total_bytes() <= max_total {
                return;
            }
            // 删除失败（如权限）时继续尝试更旧的轮转，最后截断 active 兜底。
            let _ = fs::remove_file(&oldest);
        }
        if self.total_bytes() > max_total {
            // 若仍有轮转文件无法删除，只把剩余预算留给 active，尽量不超限。
            let active_len = fs::metadata(self.active_path())
                .map(|metadata| metadata.len())
                .unwrap_or(0);
            let rotated_bytes = self.total_bytes().saturating_sub(active_len);
            let budget = max_total.saturating_sub(rotated_bytes);
            self.truncate_active_to(budget);
        }
    }

    /// 把 active 截断为最后 `limit` 字节内的完整行（保留最新内容）。
    fn truncate_active_to(&self, limit: u64) {
        let active = self.active_path();
        let Ok(metadata) = fs::metadata(&active) else {
            return;
        };
        if !metadata.is_file() || metadata.len() <= limit {
            return;
        }
        if limit == 0 {
            let _ = fs::remove_file(&active);
            return;
        }
        let len = metadata.len();
        let start = len - limit;
        let Ok(mut file) = File::open(&active) else {
            return;
        };
        let seek_to = if start > 0 { start - 1 } else { 0 };
        if file.seek(SeekFrom::Start(seek_to)).is_err() {
            return;
        }
        let to_read = len - seek_to;
        let mut buffer = Vec::new();
        if file.take(to_read).read_to_end(&mut buffer).is_err() {
            return;
        }
        let (starts_at_line_boundary, tail) = if start > 0 {
            let boundary = buffer.first() == Some(&b'\n');
            (boundary, &buffer[1..])
        } else {
            (true, &buffer[..])
        };
        let bytes: Vec<u8> = if starts_at_line_boundary {
            tail.to_vec()
        } else {
            match tail.iter().position(|&byte| byte == b'\n') {
                Some(position) => tail[position + 1..].to_vec(),
                None => Vec::new(),
            }
        };
        if bytes.is_empty() {
            let _ = fs::remove_file(&active);
            return;
        }
        self.replace_active(&bytes);
    }

    /// 原子替换 active（同目录 tmp + rename）；失败时保留旧文件。
    fn replace_active(&self, bytes: &[u8]) -> bool {
        let active = self.active_path();
        let unique = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = self.dir.join(format!(
            "{}.tmp-{}-{}",
            LOG_FILE_NAME,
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
            if file.write_all(bytes).is_err() {
                return false;
            }
            if file.sync_all().is_err() {
                return false;
            }
            drop(file);
            fs::rename(&temp, &active).is_ok()
        })();
        if !result {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

/// 识别轮转文件名后缀：`auronex.log.N`，N 为无前导零正整数。
fn parse_rotated_index(name: &str) -> Option<usize> {
    let suffix = name.strip_prefix(LOG_FILE_NAME)?.strip_prefix('.')?;
    if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if suffix.len() > 1 && suffix.starts_with('0') {
        return None;
    }
    let index: usize = suffix.parse().ok()?;
    (index >= 1).then_some(index)
}

/// `clear` 的删除范围：`auronex.log` 与 `auronex.log.*`（即 `auronex.log*`），
/// 但不匹配 `auronex.logs` 这类无关文件。
fn is_log_glob_name(name: &str) -> bool {
    name == LOG_FILE_NAME || name.starts_with("auronex.log.")
}

/// 后台日志命令。
enum LogCommand {
    Record {
        category: String,
        result: String,
        error_code: String,
    },
    Maintenance,
    Clear(SyncSender<usize>),
    Flush(SyncSender<()>),
}

/// 非阻塞日志句柄：调用方只做一次有界 `try_send`，写盘与清理在后台线程
/// 串行执行；`Clone` 共享同一 worker 与队列。
#[derive(Clone)]
pub struct LocalLog {
    sender: Option<SyncSender<LogCommand>>,
    store: Arc<LogStore>,
}

impl LocalLog {
    /// 启动后台日志线程（有界队列容量 [`LOG_CHANNEL_CAPACITY`]）。
    /// 线程创建失败时降级为"记录直接丢弃、读取/清除直接操作文件"。
    pub fn start(dir: PathBuf, policy: LogPolicy) -> LocalLog {
        let store = Arc::new(LogStore::new(dir, policy));
        let (sender, receiver) = mpsc::sync_channel::<LogCommand>(LOG_CHANNEL_CAPACITY);
        let worker_store = Arc::clone(&store);
        let spawned = thread::Builder::new()
            .name("auronex-log".to_string())
            .spawn(move || {
                while let Ok(command) = receiver.recv() {
                    match command {
                        LogCommand::Record {
                            category,
                            result,
                            error_code,
                        } => {
                            // 长会话也遵守 7 天保留：每次写入前按真实当前时间做一次
                            // 机会式清理（在 worker 线程执行，不阻塞调用方）。
                            worker_store.maintenance();
                            let entry = LogEntry {
                                timestamp: now_utc_iso(),
                                category,
                                result,
                                error_code,
                            };
                            let _ = worker_store.record(&entry);
                        }
                        LogCommand::Maintenance => worker_store.maintenance(),
                        LogCommand::Clear(reply) => {
                            let count = worker_store.clear();
                            let _ = reply.send(count);
                        }
                        LogCommand::Flush(reply) => {
                            let _ = reply.send(());
                        }
                    }
                }
            });
        let sender = if spawned.is_ok() { Some(sender) } else { None };
        LocalLog { sender, store }
    }

    /// 记录一条白名单日志（仅 `category` / `result` / `error_code`）。
    /// 调用方不等待：入队成功返回 `true`，队列满或 worker 不可用返回 `false`。
    pub fn record(&self, category: &str, result: &str, error_code: &str) -> bool {
        let Some(sender) = &self.sender else {
            return false;
        };
        let command = LogCommand::Record {
            category: category.to_string(),
            result: result.to_string(),
            error_code: error_code.to_string(),
        };
        match sender.try_send(command) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// 请求后台线程执行保留期/总量/轮转清理（非阻塞；队列满时跳过，由后续
    /// 写入时的机会式清理兜底）。
    pub fn maintenance(&self) {
        let Some(sender) = &self.sender else {
            self.store.maintenance();
            return;
        };
        match sender.try_send(LogCommand::Maintenance) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => self.store.maintenance(),
        }
    }

    /// 直接读取日志文件（不经过 worker，不阻塞写入）。
    pub fn read_view(&self) -> LogView {
        self.store.read_view()
    }

    /// 清除日志：经 worker 串行执行并等待结果（UI 操作，避免与在途写入竞争）；
    /// worker 不可用时直接清文件。
    pub fn clear(&self) -> usize {
        let Some(sender) = &self.sender else {
            return self.store.clear();
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        match sender.send(LogCommand::Clear(reply_tx)) {
            Ok(()) => match reply_rx.recv() {
                Ok(count) => count,
                Err(_) => self.store.clear(),
            },
            Err(_) => self.store.clear(),
        }
    }

    /// 受管日志文件总字节数（直接读元数据）。
    pub fn total_bytes(&self) -> u64 {
        self.store.total_bytes()
    }

    /// 测试/退出用：等待此前已入队的记录与清理全部完成后返回。
    pub fn flush(&self) {
        let Some(sender) = &self.sender else {
            return;
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if sender.send(LogCommand::Flush(reply_tx)).is_ok() {
            let _ = reply_rx.recv();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let unique = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auronex-log-store-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn entry(tag: &str) -> LogEntry {
        LogEntry {
            timestamp: "2026-12-23T03:04:05Z".to_string(),
            category: "test".to_string(),
            result: "failed".to_string(),
            error_code: tag.to_string(),
        }
    }

    fn entry_line(tag: &str) -> String {
        format!("{}\n", format_entry(&entry(tag)))
    }

    fn line_len() -> u64 {
        entry_line("E0000").len() as u64
    }

    fn policy(max_file: u64, max_total: u64, max_rotated: usize) -> LogPolicy {
        LogPolicy {
            max_days: 7,
            max_file_bytes: max_file,
            max_total_bytes: max_total,
            max_rotated_files: max_rotated,
        }
    }

    fn active(dir: &Path) -> PathBuf {
        dir.join(LOG_FILE_NAME)
    }

    fn rotated(dir: &Path, index: usize) -> PathBuf {
        dir.join(format!("{}.{}", LOG_FILE_NAME, index))
    }

    fn set_mtime(path: &Path, time: SystemTime) {
        let file = OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open for mtime");
        file.set_modified(time).expect("set mtime");
    }

    fn read_all_logs(dir: &Path) -> String {
        let mut names: Vec<String> = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name == LOG_FILE_NAME || name.starts_with("auronex.log."))
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|name| fs::read_to_string(dir.join(name)).expect("read log"))
            .collect::<Vec<_>>()
            .join("")
    }

    #[test]
    fn default_policy_matches_documented_candidates() {
        let policy = LogPolicy::default();
        assert_eq!(policy.max_days, 7);
        assert_eq!(policy.max_file_bytes, 1_048_576);
        assert_eq!(policy.max_total_bytes, 8_388_608);
        assert_eq!(policy.max_rotated_files, 3);
    }

    #[test]
    fn record_writes_whitelisted_line_with_newline_and_view_reads_old_to_new() {
        let dir = temp_dir("append");
        let store = LogStore::new(dir.clone(), LogPolicy::default());
        assert!(store.record(&entry("E1")));
        assert!(store.record(&entry("E2")));
        assert!(store.record(&entry("E3")));
        let raw = fs::read_to_string(active(&dir)).expect("active log");
        assert_eq!(
            raw,
            format!(
                "{}{}{}",
                entry_line("E1"),
                entry_line("E2"),
                entry_line("E3")
            )
        );
        let view = store.read_view();
        assert!(!view.truncated);
        assert_eq!(view.lines.len(), 3);
        assert!(view.lines[0].ends_with("error_code=E1"));
        assert!(view.lines[1].ends_with("error_code=E2"));
        assert!(view.lines[2].ends_with("error_code=E3"));
        assert_eq!(view.total_bytes, raw.len() as u64);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_redacts_sensitive_values_before_writing() {
        let dir = temp_dir("redact");
        let store = LogStore::new(dir.clone(), LogPolicy::default());
        let sensitive = LogEntry {
            timestamp: "2026-12-23T03:04:05Z".to_string(),
            category: "auth".to_string(),
            result: "failed".to_string(),
            error_code: "token=super-secret-value".to_string(),
        };
        assert!(store.record(&sensitive));
        let raw = fs::read_to_string(active(&dir)).expect("log");
        assert!(!raw.contains("super-secret-value"), "raw: {raw}");
        assert!(raw.contains("token=[REDACTED]"), "raw: {raw}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_happens_before_single_file_would_exceed_limit() {
        let dir = temp_dir("rotate");
        let len = line_len();
        let policy = LogPolicy {
            max_days: 7,
            max_file_bytes: len * 2,
            max_total_bytes: len * 100,
            max_rotated_files: 3,
        };
        let store = LogStore::new(dir.clone(), policy);
        for index in 0..6 {
            assert!(store.record(&entry(&format!("E{index:04}"))));
        }
        assert!(active(&dir).is_file(), "active remains");
        assert!(rotated(&dir, 1).is_file(), "at least one rotation happened");
        for path in [
            active(&dir),
            rotated(&dir, 1),
            rotated(&dir, 2),
            rotated(&dir, 3),
        ] {
            if path.exists() {
                let size = fs::metadata(&path).expect("metadata").len();
                assert!(
                    size <= policy.max_file_bytes,
                    "{} size {size} exceeds limit {}",
                    path.display(),
                    policy.max_file_bytes
                );
            }
        }
        // 所有条目按旧→新保留，无丢失。
        let all = read_all_logs(&dir);
        for index in 0..6 {
            assert!(
                all.contains(&format!("error_code=E{index:04}")),
                "missing E{index:04}"
            );
        }
        let view = store.read_view();
        assert_eq!(view.lines.len(), 6);
        assert!(view.lines[0].ends_with("error_code=E0000"));
        assert!(view.lines[5].ends_with("error_code=E0005"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_keeps_at_most_max_rotated_files() {
        let dir = temp_dir("max-rotated");
        let len = line_len();
        let store = LogStore::new(dir.clone(), policy(len, len * 100, 2));
        for index in 0..6 {
            assert!(store.record(&entry(&format!("E{index:04}"))));
        }
        assert!(rotated(&dir, 1).is_file());
        assert!(rotated(&dir, 2).is_file());
        assert!(
            !rotated(&dir, 3).exists(),
            "oldest rotation must be dropped"
        );
        let rotated_count = fs::read_dir(&dir)
            .expect("dir")
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with("auronex.log."))
            .count();
        assert_eq!(rotated_count, 2);
        assert!(store.total_bytes() <= len * 3);
        // 只保留最新的 3 条（.2 最旧、.1 次之、active 最新）。
        assert_eq!(
            fs::read_to_string(active(&dir)).expect("active"),
            entry_line("E0005")
        );
        assert_eq!(
            fs::read_to_string(rotated(&dir, 1)).expect(".1"),
            entry_line("E0004")
        );
        assert_eq!(
            fs::read_to_string(rotated(&dir, 2)).expect(".2"),
            entry_line("E0003")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn total_cap_prefers_deleting_oldest_rotated_and_keeps_latest() {
        let dir = temp_dir("total-cap-rotated");
        let len = line_len();
        let policy = policy(len, len * 3, 5);
        let store = LogStore::new(dir.clone(), policy);
        for index in 0..8 {
            assert!(store.record(&entry(&format!("E{index:04}"))));
            assert!(
                store.total_bytes() <= policy.max_total_bytes,
                "after E{index:04}: total {} > {}",
                store.total_bytes(),
                policy.max_total_bytes
            );
        }
        let all = read_all_logs(&dir);
        assert!(all.contains("error_code=E0007"), "latest entry kept");
        assert!(all.contains("error_code=E0006"), "second latest kept");
        assert!(all.contains("error_code=E0005"), "third latest kept");
        assert!(!all.contains("error_code=E0000"), "oldest entry dropped");
        assert!(!all.contains("error_code=E0004"), "old entries dropped");
        let view = store.read_view();
        assert_eq!(view.lines.len(), 3);
        assert!(view.lines[2].ends_with("error_code=E0007"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn total_cap_truncates_active_when_no_rotated_files_exist() {
        let dir = temp_dir("total-cap-active");
        let len = line_len();
        // 单文件上限很大不触发轮转；总量上限 2 行。
        let policy = policy(len * 100, len * 2, 3);
        let store = LogStore::new(dir.clone(), policy);
        for index in 0..5 {
            assert!(store.record(&entry(&format!("E{index:04}"))));
        }
        assert!(
            store.total_bytes() <= len * 2,
            "total {}",
            store.total_bytes()
        );
        let raw = fs::read_to_string(active(&dir)).expect("active");
        assert_eq!(
            raw,
            format!("{}{}", entry_line("E0003"), entry_line("E0004"))
        );
        let view = store.read_view();
        assert_eq!(view.lines.len(), 2);
        assert!(view.lines[0].ends_with("error_code=E0003"));
        assert!(view.lines[1].ends_with("error_code=E0004"));
        // 视图本身未截断（磁盘上只有这两行）；存储层截断发生在写入时。
        assert!(!view.truncated);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn maintenance_removes_files_older_than_max_days_by_mtime() {
        let dir = temp_dir("retention");
        let now = SystemTime::now();
        let policy = LogPolicy {
            max_days: 7,
            max_file_bytes: 1_000_000,
            max_total_bytes: 10_000_000,
            max_rotated_files: 3,
        };
        let store = LogStore::new(dir.clone(), policy);
        fs::write(active(&dir), "active\n").expect("active");
        fs::write(rotated(&dir, 1), "recent\n").expect(".1");
        fs::write(rotated(&dir, 2), "stale\n").expect(".2");
        fs::write(dir.join("other.log"), "keep me\n").expect("other");
        fs::write(dir.join("keep.txt"), "keep me too\n").expect("keep");
        set_mtime(&active(&dir), now - Duration::from_secs(60));
        set_mtime(&rotated(&dir, 1), now - Duration::from_secs(6 * 86_400));
        set_mtime(&rotated(&dir, 2), now - Duration::from_secs(8 * 86_400));
        set_mtime(
            &dir.join("other.log"),
            now - Duration::from_secs(30 * 86_400),
        );

        store.maintenance_at(now);

        assert!(active(&dir).is_file(), "fresh active kept");
        assert!(rotated(&dir, 1).is_file(), "6-day-old rotation kept");
        assert!(!rotated(&dir, 2).exists(), "8-day-old rotation removed");
        assert!(
            dir.join("other.log").is_file(),
            "foreign files are never touched"
        );
        assert!(
            dir.join("keep.txt").is_file(),
            "foreign files are never touched"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn maintenance_prunes_extra_rotated_files_and_respects_total_cap() {
        let dir = temp_dir("maintenance-extra");
        let len = line_len();
        for index in 1..=5 {
            fs::write(rotated(&dir, index), entry_line(&format!("E{index:04}"))).expect("rotated");
        }
        fs::write(active(&dir), entry_line("E0009")).expect("active");
        let policy = policy(len * 10, len * 3, 2);
        let store = LogStore::new(dir.clone(), policy);
        store.maintenance_at(SystemTime::now());
        assert!(rotated(&dir, 1).is_file());
        assert!(rotated(&dir, 2).is_file());
        assert!(!rotated(&dir, 3).exists());
        assert!(!rotated(&dir, 4).exists());
        assert!(!rotated(&dir, 5).exists());
        assert!(store.total_bytes() <= policy.max_total_bytes);
        // 最新内容保留。
        let view = store.read_view();
        assert!(
            view.lines
                .last()
                .is_some_and(|line| line.ends_with("error_code=E0009")),
            "latest active line kept: {:?}",
            view.lines
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_view_truncates_by_bytes_and_drops_partial_first_line() {
        let dir = temp_dir("view-bytes");
        let store = LogStore::new(dir.clone(), policy(10_000_000, 20_000_000, 3));
        let long_error = "x".repeat(500);
        for index in 0..150 {
            let mut item = entry(&format!("E{index:04}-{long_error}"));
            item.error_code = format!("E{index:04}-{long_error}");
            assert!(store.record(&item));
        }
        let raw = fs::read_to_string(active(&dir)).expect("active");
        assert!(raw.len() > MAX_VIEW_BYTES, "test needs byte truncation");
        let view = store.read_view();
        assert!(view.truncated, "byte truncation must set truncated");
        assert_eq!(view.total_bytes, raw.len() as u64);
        assert!(view.lines.len() <= MAX_VIEW_LINES);
        assert!(!view.lines.is_empty());
        for line in &view.lines {
            assert!(
                line.starts_with("timestamp="),
                "partial line leaked: {line}"
            );
            assert!(line.contains("error_code=E"), "partial line leaked: {line}");
        }
        let joined_len: usize = view.lines.iter().map(|line| line.len() + 1).sum();
        assert!(joined_len <= MAX_VIEW_BYTES, "view bytes {joined_len}");
        assert!(
            view.lines
                .last()
                .expect("last line")
                .contains("error_code=E0149-"),
            "newest line must be present"
        );
        assert!(
            !view
                .lines
                .iter()
                .any(|line| line.contains("error_code=E0000-")),
            "oldest line must be dropped"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_view_truncates_to_last_300_lines() {
        let dir = temp_dir("view-lines");
        let store = LogStore::new(dir.clone(), policy(10_000_000, 20_000_000, 3));
        for index in 0..320 {
            // 用短错误码让 320 行仍小于 MAX_VIEW_BYTES，从而触发行数上限。
            let mut item = entry(&format!("E{index:04}"));
            item.timestamp = index.to_string();
            assert!(store.record(&item));
        }
        let view = store.read_view();
        assert!(view.truncated, "line truncation must set truncated");
        assert_eq!(view.lines.len(), MAX_VIEW_LINES);
        assert!(
            view.lines[0].ends_with("error_code=E0020"),
            "first kept line: {}",
            view.lines[0]
        );
        assert!(
            view.lines[MAX_VIEW_LINES - 1].ends_with("error_code=E0319"),
            "last kept line: {}",
            view.lines[MAX_VIEW_LINES - 1]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_view_reads_chronologically_across_rotated_files() {
        let dir = temp_dir("view-order");
        let len = line_len();
        let store = LogStore::new(dir.clone(), policy(len, len * 50, 10));
        for index in 0..5 {
            assert!(store.record(&entry(&format!("E{index:04}"))));
        }
        assert!(rotated(&dir, 1).is_file(), "rotation must have occurred");
        let view = store.read_view();
        assert!(!view.truncated);
        assert_eq!(view.lines.len(), 5);
        for (index, line) in view.lines.iter().enumerate() {
            assert!(
                line.ends_with(&format!("error_code=E{index:04}")),
                "line {index}: {line}"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_view_on_missing_directory_returns_empty_view() {
        let dir = temp_dir("missing").join("does-not-exist");
        let store = LogStore::new(dir.clone(), LogPolicy::default());
        let view = store.read_view();
        assert!(view.lines.is_empty());
        assert!(!view.truncated);
        assert_eq!(view.total_bytes, 0);
        assert_eq!(store.total_bytes(), 0);
        assert_eq!(store.clear(), 0);
        assert!(!dir.exists(), "read/clear must not create the directory");
    }

    #[test]
    fn clear_removes_only_log_glob_files() {
        let dir = temp_dir("clear");
        fs::write(active(&dir), "a\n").expect("active");
        fs::write(rotated(&dir, 1), "b\n").expect(".1");
        fs::write(dir.join("auronex.log.bak"), "c\n").expect(".bak");
        fs::write(dir.join("keep.txt"), "keep\n").expect("keep");
        fs::write(dir.join("other.log"), "keep\n").expect("other log");
        fs::write(dir.join("auronex.logs"), "keep\n").expect("similar name");
        fs::create_dir_all(dir.join("auronex.log.dir")).expect("dir");
        let store = LogStore::new(dir.clone(), LogPolicy::default());
        let deleted = store.clear();
        assert_eq!(deleted, 3, "active + .1 + .bak");
        assert!(!active(&dir).exists());
        assert!(!rotated(&dir, 1).exists());
        assert!(!dir.join("auronex.log.bak").exists());
        assert!(dir.join("keep.txt").is_file());
        assert!(dir.join("other.log").is_file());
        assert!(dir.join("auronex.logs").is_file());
        assert!(dir.join("auronex.log.dir").is_dir());
        assert_eq!(store.total_bytes(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn total_bytes_sums_only_managed_log_files() {
        let dir = temp_dir("total-bytes");
        fs::write(active(&dir), "12345").expect("active");
        fs::write(rotated(&dir, 1), "123").expect(".1");
        fs::write(dir.join("auronex.log.bak"), "not managed").expect("bak");
        fs::write(dir.join("other.txt"), "not managed").expect("other");
        let store = LogStore::new(dir.clone(), LogPolicy::default());
        assert_eq!(store.total_bytes(), 8);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_failure_cleans_old_rotations_and_returns_false_without_panic() {
        let dir = temp_dir("write-failure");
        // 把 active 路径做成目录，使追加写入稳定失败（跨平台可复现）。
        fs::create_dir_all(active(&dir)).expect("active dir");
        fs::write(rotated(&dir, 1), "old rotation 1\n").expect(".1");
        fs::write(rotated(&dir, 2), "old rotation 2\n").expect(".2");
        let store = LogStore::new(dir.clone(), LogPolicy::default());
        assert!(
            !store.record(&entry("E1")),
            "writing to a directory must fail cleanly"
        );
        assert!(
            !rotated(&dir, 1).exists(),
            "old rotation must be pruned before retry"
        );
        assert!(
            !rotated(&dir, 2).exists(),
            "old rotation must be pruned before retry"
        );
        assert!(active(&dir).is_dir(), "active path untouched");
        // 再写一次仍不 panic、仍返回 false。
        assert!(!store.record(&entry("E2")));
        assert!(store.read_view().lines.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_failure_on_readonly_active_prunes_rotations() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("readonly-active");
        fs::write(active(&dir), "existing\n").expect("active");
        let path = active(&dir);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).expect("chmod readonly");
        // 以 root 运行时只读文件仍可写，跳过该场景，避免误报。
        let can_append = OpenOptions::new().append(true).open(&path).is_ok();
        if can_append {
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        fs::write(rotated(&dir, 1), "old\n").expect(".1");
        let store = LogStore::new(dir.clone(), LogPolicy::default());
        assert!(!store.record(&entry("E1")), "read-only active must fail");
        assert!(
            !rotated(&dir, 1).exists(),
            "old rotation cleaned on retry path"
        );
        assert_eq!(fs::read_to_string(&path).expect("active"), "existing\n");
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_at_is_not_time_dependent_and_maintenance_at_handles_expiry() {
        let dir = temp_dir("record-at-now");
        let now = SystemTime::now();
        fs::write(rotated(&dir, 1), "very old rotation\n").expect("old rotation");
        set_mtime(&rotated(&dir, 1), now - Duration::from_secs(30 * 86_400));
        let store = LogStore::new(
            dir.clone(),
            LogPolicy {
                max_days: 7,
                max_file_bytes: 1_000_000,
                max_total_bytes: 10_000_000,
                max_rotated_files: 3,
            },
        );
        // 即使传入未来时间，record_at 也只追加/轮转，不按时间删除旧文件。
        let future = now + Duration::from_secs(60 * 86_400);
        assert!(store.record_at(&entry("E1"), future));
        assert!(rotated(&dir, 1).is_file(), "record_at must not age-prune");
        assert!(fs::read_to_string(active(&dir))
            .expect("active")
            .contains("error_code=E1"));
        // 7 天保留由 maintenance_at 按 mtime 执行（旧轮转与按真实时间写入的
        // active 相对未来时间都已过期）。
        store.maintenance_at(future);
        assert!(
            !rotated(&dir, 1).exists(),
            "expired rotation removed by maintenance_at"
        );
        assert!(
            !active(&dir).exists(),
            "expired active removed by maintenance_at"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_log_worker_prunes_expired_logs_before_writing() {
        let dir = temp_dir("local-retention");
        let now = SystemTime::now();
        fs::write(rotated(&dir, 1), "expired rotation\n").expect(".1");
        set_mtime(&rotated(&dir, 1), now - Duration::from_secs(30 * 86_400));
        let log = LocalLog::start(
            dir.clone(),
            LogPolicy {
                max_days: 7,
                max_file_bytes: 1_000_000,
                max_total_bytes: 10_000_000,
                max_rotated_files: 3,
            },
        );
        assert!(log.record("ssh", "failed", "auth_failed"));
        log.flush();
        assert!(
            !rotated(&dir, 1).exists(),
            "worker maintenance before write removes expired logs"
        );
        let view = log.read_view();
        assert_eq!(view.lines.len(), 1);
        assert!(view.lines[0].contains("error_code=auth_failed"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn view_serializes_camel_case_for_frontend() {
        let dir = temp_dir("serialize");
        let store = LogStore::new(dir.clone(), LogPolicy::default());
        assert!(store.record(&entry("E1")));
        let json = serde_json::to_value(store.read_view()).expect("serialize");
        assert!(json["lines"].is_array());
        assert_eq!(json["truncated"], false);
        assert!(json["totalBytes"].is_number());
        assert!(json.get("total_bytes").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_log_records_nonblocking_and_flush_makes_entries_visible() {
        let dir = temp_dir("local-log");
        let log = LocalLog::start(dir.clone(), LogPolicy::default());
        assert!(log.record("ssh", "failed", "auth_failed"));
        assert!(log.record("sftp", "failed", "sftp_io_timeout"));
        log.flush();
        let view = log.read_view();
        assert_eq!(view.lines.len(), 2, "lines: {:?}", view.lines);
        assert!(view.lines[0].contains("category=ssh result=failed error_code=auth_failed"));
        assert!(view.lines[0].starts_with("timestamp="));
        assert!(view.lines[1].contains("category=sftp result=failed error_code=sftp_io_timeout"));
        assert!(log.total_bytes() > 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_log_clear_is_serialized_after_pending_records() {
        let dir = temp_dir("local-clear");
        let log = LocalLog::start(dir.clone(), LogPolicy::default());
        assert!(log.record("ssh", "failed", "auth_failed"));
        // 未 flush 直接 clear：worker 必须按 FIFO 先写后清。
        assert_eq!(log.clear(), 1);
        assert!(log.read_view().lines.is_empty());
        assert_eq!(log.total_bytes(), 0);
        // 清除后仍可继续记录。
        assert!(log.record("ssh", "failed", "connect_failed"));
        log.flush();
        let view = log.read_view();
        assert_eq!(view.lines.len(), 1);
        assert!(view.lines[0].contains("error_code=connect_failed"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_log_failures_never_panic_or_block() {
        let dir = temp_dir("local-failure");
        // 日志目录被普通文件占住：所有写入都会失败，但调用方不受影响。
        let blocked = dir.join("blocked");
        fs::write(&blocked, b"not a directory").expect("blocker");
        let log = LocalLog::start(blocked.clone(), LogPolicy::default());
        for index in 0..64 {
            let _ = log.record("ssh", "failed", &format!("E{index:04}"));
        }
        log.flush();
        log.maintenance();
        assert!(log.read_view().lines.is_empty());
        assert_eq!(log.clear(), 0);
        assert_eq!(log.total_bytes(), 0);
        assert!(blocked.is_file(), "blocker untouched");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_log_maintenance_is_processed_in_order() {
        let dir = temp_dir("local-maint");
        let now = SystemTime::now();
        fs::write(rotated(&dir, 1), "stale\n").expect(".1");
        set_mtime(&rotated(&dir, 1), now - Duration::from_secs(30 * 86_400));
        let log = LocalLog::start(
            dir.clone(),
            LogPolicy {
                max_days: 7,
                max_file_bytes: 1_000_000,
                max_total_bytes: 10_000_000,
                max_rotated_files: 3,
            },
        );
        log.maintenance();
        log.flush();
        assert!(
            !rotated(&dir, 1).exists(),
            "expired rotation removed by worker"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_log_clone_shares_worker_and_queue() {
        let dir = temp_dir("local-clone");
        let log = LocalLog::start(dir.clone(), LogPolicy::default());
        let clone = log.clone();
        assert!(clone.record("app", "started", "ok"));
        clone.flush();
        let view = log.read_view();
        assert_eq!(view.lines.len(), 1);
        assert!(view.lines[0].contains("category=app result=started error_code=ok"));
        let _ = fs::remove_dir_all(&dir);
    }
}
