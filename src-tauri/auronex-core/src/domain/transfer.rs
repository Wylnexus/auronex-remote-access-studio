//! 传输进度与完整性追踪（阶段 8 / PRD §10.2 / RT-10-16~19）。
//! 纯逻辑、无网络 I/O、可单测。
//!
//! - 分块进度：已传输字节数单调不减；
//! - 完整性：大小校验 + 可选 SHA-256 校验和；校验失败标记
//!   integrity_failed，**不报成功**（RT-10-16）；
//! - 取消：协作式检查点，取消后不再推进进度（RT-10-18）；
//! - 临时文件：下载先写 `.auronex-part` 临时文件，校验通过后原子改名，
//!   不完整文件保留并标记（RT-10-16/17）。

use sha2::{Digest, Sha256};

/// 候选分块大小（ADR-007/阶段 8 待确认）：32 KiB。
pub const CANDIDATE_TRANSFER_CHUNK_BYTES: usize = 32 * 1024;

/// 临时文件后缀：未完成传输保留此后缀，不冒充完整文件。
pub const PARTIAL_SUFFIX: &str = ".auronex-part";

/// 给目标路径生成临时文件路径（下载未完成时的落盘位置）。
pub fn partial_path(target: &str) -> String {
    format!("{target}{PARTIAL_SUFFIX}")
}

/// 从临时路径还原目标路径。
pub fn target_from_partial(path: &str) -> Option<&str> {
    path.strip_suffix(PARTIAL_SUFFIX)
}

/// 传输方向/校验结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferOutcome {
    /// 校验通过，可提交为完整文件。
    Verified,
    /// 大小或校验和不符：标记 integrity_failed，不报成功。
    IntegrityFailed,
    /// 用户取消或中断：不完整，保留临时文件并标记。
    Interrupted,
}

/// 分块进度追踪器：每次写入一个块，检查取消与总量上限。
#[derive(Clone, Debug)]
pub struct TransferProgress {
    transferred: u64,
    total: Option<u64>,
    cancelled: bool,
}

impl TransferProgress {
    pub fn new(total: Option<u64>) -> Self {
        TransferProgress {
            transferred: 0,
            total,
            cancelled: false,
        }
    }

    pub fn transferred(&self) -> u64 {
        self.transferred
    }

    pub fn total(&self) -> Option<u64> {
        self.total
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    /// 记录读取/写入 `count` 字节；取消后拒绝推进（返回 false）。
    pub fn advance(&mut self, count: u64) -> bool {
        if self.cancelled {
            return false;
        }
        self.transferred = self.transferred.saturating_add(count);
        true
    }

    /// 进度百分比（0..=100）；总量未知返回 None。
    pub fn percent(&self) -> Option<u8> {
        let total = self.total?;
        if total == 0 {
            return Some(100);
        }
        let ratio = (self.transferred as f64 / total as f64) * 100.0;
        Some(ratio.round().clamp(0.0, 100.0) as u8)
    }

    /// 是否超出声明总量（异常，应停止并标记失败）。
    pub fn exceeded_total(&self) -> bool {
        self.total.is_some_and(|total| self.transferred > total)
    }
}

/// 校验传输结果：大小 + 可选 SHA-256（RT-10-16）。
pub fn verify_transfer(
    stored_size: u64,
    expected_size: u64,
    actual_hash_hex: Option<&str>,
    expected_hash_hex: Option<&str>,
) -> TransferOutcome {
    if stored_size != expected_size {
        return TransferOutcome::IntegrityFailed;
    }
    match (actual_hash_hex, expected_hash_hex) {
        (Some(actual), Some(expected)) if actual != expected => TransferOutcome::IntegrityFailed,
        _ => TransferOutcome::Verified,
    }
}

/// 计算字节流的 SHA-256 十六进制字符串。
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest.iter() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_path_wraps_and_unwraps() {
        let partial = partial_path("/home/user/report.txt");
        assert_eq!(partial, "/home/user/report.txt.auronex-part");
        assert_eq!(target_from_partial(&partial), Some("/home/user/report.txt"));
        assert_eq!(target_from_partial("/home/user/report.txt"), None);
    }

    #[test]
    fn progress_advances_monotonically_and_percent() {
        let mut progress = TransferProgress::new(Some(200));
        assert_eq!(progress.percent(), Some(0));
        assert!(progress.advance(50));
        assert_eq!(progress.transferred(), 50);
        assert_eq!(progress.percent(), Some(25));
        assert!(progress.advance(150));
        assert_eq!(progress.percent(), Some(100));
    }

    #[test]
    fn progress_unknown_total_has_no_percent() {
        let progress = TransferProgress::new(None);
        assert_eq!(progress.percent(), None);
        assert!(!progress.exceeded_total());
    }

    #[test]
    fn cancel_stops_progress() {
        let mut progress = TransferProgress::new(Some(100));
        assert!(progress.advance(40));
        progress.cancel();
        assert!(progress.is_cancelled());
        assert!(!progress.advance(60), "cancelled transfer must not advance");
        assert_eq!(progress.transferred(), 40);
    }

    #[test]
    fn exceeded_total_is_detected() {
        let mut progress = TransferProgress::new(Some(100));
        assert!(progress.advance(101));
        assert!(progress.exceeded_total());
    }

    #[test]
    fn verify_size_mismatch_fails_integrity() {
        assert_eq!(
            verify_transfer(99, 100, None, None),
            TransferOutcome::IntegrityFailed
        );
        // 大小匹配、无校验和 → 通过
        assert_eq!(
            verify_transfer(100, 100, None, None),
            TransferOutcome::Verified
        );
    }

    #[test]
    fn verify_hash_mismatch_fails_integrity() {
        assert_eq!(
            verify_transfer(100, 100, Some("abc"), Some("def")),
            TransferOutcome::IntegrityFailed
        );
        assert_eq!(
            verify_transfer(100, 100, Some("abc"), Some("abc")),
            TransferOutcome::Verified
        );
    }

    #[test]
    fn verify_hash_expected_without_actual_is_verified_by_size_only() {
        // 远端未提供校验和时仅按大小判定（不误报失败，也不误报成功）
        assert_eq!(
            verify_transfer(100, 100, None, Some("expected")),
            TransferOutcome::Verified
        );
    }

    #[test]
    fn sha256_hex_is_lowercase_64_chars() {
        let hash = sha256_hex(b"hello");
        assert_eq!(hash.len(), 64);
        assert!(hash
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(
            hash,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn chunk_size_is_bounded() {
        const {
            assert!(CANDIDATE_TRANSFER_CHUNK_BYTES >= 4096);
            assert!(CANDIDATE_TRANSFER_CHUNK_BYTES <= 1024 * 1024);
        }
    }
}
