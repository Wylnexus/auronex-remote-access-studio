//! 平台头文件：`security` 模块对外导出（阶段 9 增加外部链接白名单）。
//!
//! `url_policy` 是外部链接/系统浏览器打开的唯一校验入口；业务命令不得
//! 自行拼接或放宽 URL 白名单（PROJECT_STRUCTURE §3：安全规则集中实现）。

pub mod algorithm_policy;
pub mod host_key;
pub mod url_policy;

pub use algorithm_policy::{AlgorithmPolicy, NegotiatedAlgorithms};
pub use host_key::{HostKeyFingerprint, HostKeyRepository, TrustDecision};
pub use url_policy::{
    validate_external_url, UrlRejection, OFFICIAL_RELEASE_API_URL, OFFICIAL_RELEASE_PAGE,
    OFFICIAL_REPO_URL,
};
