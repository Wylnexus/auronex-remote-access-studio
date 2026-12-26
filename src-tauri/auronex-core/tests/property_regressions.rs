//! 属性测试与历史缺陷回归（阶段 12 / C13）。
//!
//! 提取自 BUILD_BASELINE §8.5/§8.6/§11 与 verifier5 复验记录中的“触发条件 →
//! 应始终成立的性质”。每个测试名称标注对应历史缺陷编号，便于追溯。
//!
//! 说明： ACL 缺陷（C7 / BUILD_BASELINE §11）属于跨文件清单一致性，无法用
//! 随机生成数据表达为属性测试，已由 `lib.rs::every_registered_command_is_acl_allowlisted`
//! 与 `src/tests/security_config.test.ts` 回归测试覆盖；本文件补充“先复现旧条件、
//! 再验证修复后性质”的 Rust 侧属性测试。

use std::time::{Duration, Instant};

use auronex_core::domain::auth_policy::{AuthAttemptError, AuthAttemptPolicy, AuthAttemptTracker};
use auronex_core::domain::keepalive::{KeepaliveSchedule, KeepaliveTracker};
use auronex_core::domain::session::CANDIDATE_INPUT_QUEUE_CAPACITY;
use auronex_core::security::host_key::{HostKeyFingerprint, HostKeyRepository, TrustDecision};
use auronex_core::storage::{Database, Host, HostRepository};
use proptest::prelude::*;

fn valid_fingerprint(seed: u8) -> HostKeyFingerprint {
    let mut bytes = [0u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = seed.wrapping_add(index as u8);
    }
    HostKeyFingerprint::from_key_blob("ssh-ed25519", &bytes).expect("valid fingerprint")
}

fn sample_host(id: &str, seed: u8, port: u16) -> Host {
    Host {
        id: id.to_string(),
        name: format!("host-{}", seed),
        group_id: None,
        address: "10.0.0.1".to_string(),
        port,
        username: "root".to_string(),
        tags_json: "[]".to_string(),
        credential_ref: Some(format!("host/{}", id)),
        favorite: true,
        last_connected_at: Some(12345),
        updated_at: 1,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// verifier5 / M1（§8.5）：指纹变更验收必须同时比对算法与指纹，
    /// `trust_new` 绝不静默覆盖已信任记录；`Changed` 永远不可直接连接。
    #[test]
    fn host_key_gate_never_silently_accepts_changed_key(
        seed_a in 1u8..=255u8,
        seed_b in 1u8..=255u8,
        port in 1u16..=65535u16,
    ) {
        let db = Database::open_in_memory().expect("memory db");
        let repo = HostKeyRepository::new(&db);
        let old = valid_fingerprint(seed_a);
        let presented = valid_fingerprint(seed_b);
        repo.trust_new("127.0.0.1", port, &old, 1).expect("pin");
        let decision = repo.verify("127.0.0.1", port, &presented).expect("verify");
        if old.sha256 == presented.sha256 {
            prop_assert!(decision.may_connect());
        } else {
            prop_assert!(!decision.may_connect());
            let changed_ok = matches!(&decision, TrustDecision::Changed { stored, .. }
                if stored.sha256 == old.sha256);
            prop_assert!(changed_ok);
            prop_assert!(repo.trust_new("127.0.0.1", port, &presented, 2).is_err());
            prop_assert!(repo.verify("127.0.0.1", port, &old).expect("verify").may_connect());
        }
    }

    /// verifier5 / M1：`replace_trusted` 必须携带用户见过的旧指纹（CAS），
    /// 陈旧确认一律拒绝；成功后新指纹为唯一可信值。
    #[test]
    fn replace_trusted_requires_exact_expected_old_fingerprint(
        seed_a in 1u8..=255u8,
        seed_b in 1u8..=255u8,
        seed_stale in 1u8..=255u8,
    ) {
        let db = Database::open_in_memory().expect("memory db");
        let repo = HostKeyRepository::new(&db);
        let old = valid_fingerprint(seed_a);
        let new = valid_fingerprint(seed_b);
        let stale = valid_fingerprint(seed_stale);
        repo.trust_new("127.0.0.1", 22, &old, 1).expect("pin");
        repo.replace_trusted("127.0.0.1", 22, &old, &new, 2).expect("replace");
        if stale.sha256 != new.sha256 {
            prop_assert!(repo.replace_trusted("127.0.0.1", 22, &stale, &old, 3).is_err());
        }
        prop_assert!(repo.verify("127.0.0.1", 22, &new).expect("verify").may_connect());
    }

    /// verifier5 认证退避：过早失败必须被拒绝，达到退避窗口后允许失败计数。
    #[test]
    fn auth_backoff_rejects_failures_before_window(
        attempts in 1usize..=4,
        base_ms in 50u64..=500,
    ) {
        let policy = AuthAttemptPolicy::new(5, Duration::from_millis(base_ms), Duration::from_secs(4))
            .expect("policy");
        let mut tracker = AuthAttemptTracker::new(policy);
        let t0 = Instant::now();
        prop_assert!(tracker.register_failure(t0).is_ok());
        for _ in 1..attempts {
            let too_early = matches!(
                tracker.register_failure(t0 + Duration::from_millis(base_ms / 2)),
                Err(AuthAttemptError::WaitNotElapsed { .. })
            );
            prop_assert!(too_early);
        }
        prop_assert!(tracker.check_retry_allowed(t0 + Duration::from_millis(base_ms)).is_ok());
    }

    /// verifier5 keepalive：刚发送后未满一个完整间隔，绝不能计未应答。
    #[test]
    fn keepalive_does_not_count_missed_before_full_interval(
        interval_secs in 1u64..=120,
    ) {
        let interval = Duration::from_secs(interval_secs);
        let schedule = KeepaliveSchedule::new(interval, 3).expect("schedule");
        let t0 = Instant::now();
        let mut tracker = KeepaliveTracker::new(schedule, t0);
        prop_assert!(!tracker.should_send(t0));
        let send_at = t0 + interval;
        prop_assert!(tracker.should_send(send_at));
        tracker.mark_sent(send_at);
        prop_assert!(!tracker.mark_missed(send_at + interval - Duration::from_millis(1)));
        prop_assert_eq!(tracker.missed(), 0);
        prop_assert!(tracker.mark_missed(send_at + interval));
        prop_assert_eq!(tracker.missed(), 1);
    }

    /// RT-05-06/09：主机复制绝不继承已保存凭据引用与连接历史。
    #[test]
    fn copied_host_never_inherits_credentials_or_history(
        seed in 1u8..=255u8,
        port in 1u16..=65535u16,
    ) {
        let db = Database::open_in_memory().expect("memory db");
        let repo = HostRepository::new(&db);
        let host = sample_host("h-src", seed, port);
        repo.insert(&host).expect("insert");
        let copy = auronex_core::domain::host_service::copy_host(
            &host,
            "h-copy".to_string(),
            "host-copy".to_string(),
            2,
        )
        .expect("copy");
        prop_assert_ne!(copy.id.as_str(), host.id.as_str());
        prop_assert!(copy.credential_ref.is_none());
        prop_assert!(copy.last_connected_at.is_none());
        repo.insert(&copy).expect("insert copy");
        let loaded = repo.get("h-copy").expect("get").expect("exists");
        prop_assert!(loaded.credential_ref.is_none());
        prop_assert!(loaded.last_connected_at.is_none());
    }

    /// RT-07-21/22：输入队列容量恒定有界且大于 0，防止无界增长。
    #[test]
    fn input_queue_capacity_is_bounded_and_positive(seed in 1usize..=1000) {
        prop_assert!(CANDIDATE_INPUT_QUEUE_CAPACITY > 0);
        prop_assert!(CANDIDATE_INPUT_QUEUE_CAPACITY <= 4096);
        prop_assert!(seed % (CANDIDATE_INPUT_QUEUE_CAPACITY + 1) <= CANDIDATE_INPUT_QUEUE_CAPACITY);
    }
}

/// 回归测试（无法用随机属性表达）：ACL 清单一致性（C7 / BUILD_BASELINE §11）
/// 由 `lib.rs::every_registered_command_is_acl_allowlisted` 与
/// `src/tests/security_config.test.ts` 双端守护。此处防止其被误删。
#[test]
fn acl_regression_is_enforced_in_shell_crate() {
    let lib = include_str!("../../src/lib.rs");
    assert!(lib.contains("fn every_registered_command_is_acl_allowlisted"));
}
