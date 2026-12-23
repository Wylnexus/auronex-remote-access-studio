//! 平台能力适配（PRD §13 / RT-13-01/02/05~08 / ADR-006）。
//!
//! - `preflight`：首次运行/重试时的环境预检（OS、版本、架构、数据目录权限、
//!   系统 WebView 候选检查），只读探测，不自动安装运行时、不自动提权；
//! - `browser`：把已通过白名单校验的官方 HTTPS 链接交给系统浏览器打开，
//!   直接传参、不经 shell、不等待子进程退出、不使用内嵌浏览器。

pub mod browser;
pub mod preflight;

pub use browser::open_url_in_system_browser;
pub use preflight::{current_report, EnvironmentReport};
