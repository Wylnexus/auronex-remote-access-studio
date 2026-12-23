//! 首次运行环境预检（PRD §13 / RT-13-01/02/03/05/06/07/08 / ADR-006）。
//!
//! 检查 OS 与版本、CPU 架构、数据目录可写性与系统 WebView 可用性，输出
//! 稳定的 `EnvironmentReport`：不受支持时给出 `reason_code` 与中文短原因，
//! 阻止核心连接功能，但**不自动安装运行时、不自动提权、不删除数据**。
//!
//! 最低版本全部为**候选值**（OPEN_QUESTIONS Q-01 待确认），集中定义在本文件
//! 顶部常量与 `LINUX_MINIMUMS` 表中，确认后只需改常量与对应单测边界：
//! - macOS ≥ 12.0（Monterey）
//! - Windows ≥ 10 build 17763（1809）
//! - Linux：Debian ≥ 11、Ubuntu ≥ 22.04、RHEL ≥ 9、Fedora ≥ 38
//!
//! 平台读取用 `#[cfg]` 隔离：macOS 调 `sw_vers -productVersion`；Windows 查
//! 注册表 `CurrentBuildNumber` 与 WebView2 客户端键；Linux 读 `/etc/os-release`。
//! 纯解析函数与 `build_report` 不依赖平台，可在任意平台单测；本机（macOS）
//! 只实际运行 macOS 分支，Windows/Linux 的读取分支未在对应平台执行。

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// macOS 候选最低版本（Q-01 待确认）。
pub const MIN_MACOS_MAJOR: u64 = 12;
/// macOS 候选最低次版本（Q-01 待确认）。
pub const MIN_MACOS_MINOR: u64 = 0;
/// Windows 候选最低 build（17763 = Windows 10 1809；Q-01 待确认）。
pub const MIN_WINDOWS_BUILD: u32 = 17763;

/// Linux 候选最低版本表（Q-01 待确认）：发行版 `ID`（小写）与最低 `VERSION_ID`。
pub const LINUX_MINIMUMS: [(&str, (u64, u64)); 4] = [
    ("debian", (11, 0)),
    ("ubuntu", (22, 4)),
    ("rhel", (9, 0)),
    ("fedora", (38, 0)),
];

/// 环境预检报告（`serde` camelCase，与前端 `EnvironmentReport` 对齐）。
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentReport {
    /// `"macos"` | `"windows"` | `"linux"` | `"other"`。
    pub os: String,
    /// 展示用短版本，如 `"14.6"` / `"10.0.19045"` / `"ubuntu 24.04"`；无法读取时为 `"unknown"`。
    pub os_version: String,
    /// `"aarch64"` | `"x86_64"` | `"other"`。
    pub arch: String,
    /// OS、架构、数据目录、WebView 全部通过时为 `true`。
    pub supported: bool,
    /// 第一个失败项：`os_too_old` | `unsupported_os` | `unsupported_arch` |
    /// `data_dir_not_writable` | `webview_missing`。
    pub reason_code: Option<String>,
    /// 中文简短原因（含候选最低版本说明）；通过时为 `None`。
    pub reason: Option<String>,
    /// 数据目录是否可写（创建目录 + 写探针文件并删除）。
    pub data_dir_writable: bool,
    /// `"present"` | `"missing"` | `"unknown"`。
    pub webview: String,
    /// 展示用候选最低要求。
    pub minimum_os: String,
}

/// 当前 OS 的稳定标识（编译期决定，运行期不变化）。
fn current_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "other"
    }
}

/// 展示用候选最低要求（Q-01 待确认）。
pub fn minimum_os_for(os: &str) -> String {
    match os {
        "macos" => format!("macOS {MIN_MACOS_MAJOR}.{MIN_MACOS_MINOR}"),
        "windows" => format!("Windows 10 build {MIN_WINDOWS_BUILD}（1809）"),
        "linux" => "Debian 11 / Ubuntu 22.04 / RHEL 9 / Fedora 38".to_string(),
        _ => "不受支持".to_string(),
    }
}

/// 纯函数：把 `aarch64`/`arm64` 归一为 `aarch64`，`x86_64`/`amd64`/`x64`
/// 归一为 `x86_64`，其余一律 `other`。
pub fn normalize_arch(input: &str) -> String {
    match input.trim().to_ascii_lowercase().as_str() {
        "aarch64" | "arm64" => "aarch64".to_string(),
        "x86_64" | "amd64" | "x64" => "x86_64".to_string(),
        _ => "other".to_string(),
    }
}

/// 纯函数：解析 `major.minor[.patch]` 形式版本号；`major` 必需，`minor`
/// 缺省为 0，其余分量必须为数字（如 `26.6.2` → `(26, 6)`）。
fn parse_major_minor(input: &str) -> Option<(u64, u64)> {
    let line = input.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut parts = line.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = match parts.next() {
        Some(value) => value.parse::<u64>().ok()?,
        None => 0,
    };
    for rest in parts {
        rest.parse::<u64>().ok()?;
    }
    Some((major, minor))
}

/// 纯函数：解析 macOS 版本输出（`sw_vers -productVersion`，如 `"14.6"`、
/// `"26.6.2"`、`"12"`）为 `(major, minor)`；非法/空输入返回 `None`。
pub fn parse_macos_version(input: &str) -> Option<(u64, u64)> {
    parse_major_minor(input)
}

/// 纯函数：解析 Windows build 号，兼容：
/// - 纯数字 `"19045"`；
/// - `reg query ... /v CurrentBuildNumber` 输出行（`CurrentBuildNumber  REG_SZ  19045`）；
/// - `cmd /C ver` 输出（`Microsoft Windows [Version 10.0.19045.3803]`）；
/// - 点分版本 `"10.0.19045"`（取第 3 段）。
pub fn parse_windows_build(input: &str) -> Option<u32> {
    // 1) reg query 输出：优先取 CurrentBuildNumber 所在行的最后一个数字 token。
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.to_ascii_lowercase().contains("currentbuildnumber") {
            if let Some(token) = trimmed.split_whitespace().last() {
                if let Ok(build) = token.parse::<u32>() {
                    return Some(build);
                }
            }
        }
    }
    // 2) `[Version 10.0.19045.3803]` 或 `10.0.19045`：取第 3 段数字。
    for token in
        input.split(|c: char| c.is_whitespace() || matches!(c, '[' | ']' | '(' | ')' | ','))
    {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() >= 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        {
            if let Ok(build) = parts[2].parse::<u32>() {
                return Some(build);
            }
        }
    }
    // 3) 纯数字输入。
    let trimmed = input.trim();
    if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return trimmed.parse::<u32>().ok();
    }
    None
}

/// `parse_linux_os_release` 的解析结果（只取判定所需字段）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinuxRelease {
    /// `ID`（小写），如 `"ubuntu"`、`"debian"`、`"rhel"`、`"fedora"`。
    pub id: String,
    /// `VERSION_ID`，如 `"24.04"`、`"11"`、`"9.4"`、`"38"`。
    pub version_id: String,
    /// `PRETTY_NAME`，仅用于展示回退。
    pub pretty_name: String,
}

/// 纯函数：解析 `/etc/os-release` 内容（`KEY=VALUE`，值可带单/双引号，
/// 忽略空行与 `#` 注释行）。
pub fn parse_linux_os_release(content: &str) -> LinuxRelease {
    let mut release = LinuxRelease::default();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = unquote_os_release(value.trim());
        match key.trim() {
            "ID" => release.id = value.to_ascii_lowercase(),
            "VERSION_ID" => release.version_id = value,
            "PRETTY_NAME" => release.pretty_name = value,
            _ => {}
        }
    }
    release
}

/// 去掉 os-release 值两侧成对的单/双引号（兼容 `\"` 转义）。
fn unquote_os_release(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            let inner = &value[1..value.len() - 1];
            return inner.replace("\\\"", "\"").replace("\\\\", "\\");
        }
    }
    value.to_string()
}

/// Linux 发行版支持判定结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinuxSupport {
    /// 在候选支持列表内且版本达标。
    Supported,
    /// 在候选支持列表内但版本低于候选最低要求（或版本无法确认）。
    TooOld,
    /// 不在候选支持列表内（未知发行版）。
    UnsupportedDistro,
}

/// 纯函数：按 `LINUX_MINIMUMS` 判定 Linux 发行版是否受支持。
pub fn linux_support(release: &LinuxRelease) -> LinuxSupport {
    let Some((_, minimum)) = LINUX_MINIMUMS
        .iter()
        .find(|(id, _)| *id == release.id.as_str())
    else {
        return LinuxSupport::UnsupportedDistro;
    };
    match parse_major_minor(&release.version_id) {
        Some(version) if version >= *minimum => LinuxSupport::Supported,
        _ => LinuxSupport::TooOld,
    }
}

/// Linux 展示版本：`"ubuntu 24.04"`（优先 `ID VERSION_ID`，回退 `PRETTY_NAME`）。
#[cfg(any(target_os = "linux", test))]
fn linux_display_version(release: &LinuxRelease) -> String {
    if !release.id.is_empty() && !release.version_id.is_empty() {
        format!("{} {}", release.id, release.version_id)
    } else if !release.pretty_name.is_empty() {
        release.pretty_name.clone()
    } else if !release.id.is_empty() {
        release.id.clone()
    } else {
        "unknown".to_string()
    }
}

/// 内部判定结果：OS/版本是否通过，以及失败时的稳定原因码与中文原因。
#[derive(Clone, Debug, PartialEq, Eq)]
struct SystemCheck {
    supported: bool,
    reason_code: Option<&'static str>,
    reason: Option<String>,
}

impl SystemCheck {
    // 未支持的其它 OS 目标上不会走到"通过"分支，避免 dead_code 警告。
    #[cfg_attr(
        not(any(target_os = "macos", target_os = "windows", target_os = "linux")),
        allow(dead_code)
    )]
    fn ok() -> Self {
        SystemCheck {
            supported: true,
            reason_code: None,
            reason: None,
        }
    }

    fn fail(code: &'static str, reason: String) -> Self {
        SystemCheck {
            supported: false,
            reason_code: Some(code),
            reason: Some(reason),
        }
    }
}

/// OS 版本判定（macOS）：≥ 候选最低 `MIN_MACOS_MAJOR.MIN_MACOS_MINOR`。
#[cfg(any(target_os = "macos", test))]
fn check_macos_version(version: &str) -> SystemCheck {
    let minimum = minimum_os_for("macos");
    match parse_macos_version(version) {
        Some(version) if version >= (MIN_MACOS_MAJOR, MIN_MACOS_MINOR) => SystemCheck::ok(),
        Some(_) => SystemCheck::fail(
            "os_too_old",
            format!(
                "当前 macOS 版本低于候选最低要求 {minimum}（Q-01 待确认）；请升级系统后重试"
            ),
        ),
        None => SystemCheck::fail(
            "os_too_old",
            format!(
                "无法确认当前 macOS 版本，低于候选最低要求 {minimum}（Q-01 待确认）；为避免不兼容，核心连接功能已禁用"
            ),
        ),
    }
}

/// OS 版本判定（Windows）：build ≥ 候选最低 `MIN_WINDOWS_BUILD`。
#[cfg(any(target_os = "windows", test))]
fn check_windows_version(build: Option<u32>) -> SystemCheck {
    let minimum = minimum_os_for("windows");
    match build {
        Some(build) if build >= MIN_WINDOWS_BUILD => SystemCheck::ok(),
        Some(_) => SystemCheck::fail(
            "os_too_old",
            format!(
                "当前 Windows 版本低于候选最低要求 {minimum}（Q-01 待确认）；请升级系统后重试"
            ),
        ),
        None => SystemCheck::fail(
            "os_too_old",
            format!(
                "无法确认当前 Windows 版本，低于候选最低要求 {minimum}（Q-01 待确认）；为避免不兼容，核心连接功能已禁用"
            ),
        ),
    }
}

/// OS 版本判定（Linux）：候选支持 Debian/Ubuntu/RHEL/Fedora，其余发行版
/// 判为 `unsupported_os`；已知发行版但版本过低或无法确认判为 `os_too_old`。
#[cfg(any(target_os = "linux", test))]
fn check_linux_release(release: &LinuxRelease) -> SystemCheck {
    let minimum = minimum_os_for("linux");
    let display = linux_display_version(release);
    match linux_support(release) {
        LinuxSupport::Supported => SystemCheck::ok(),
        LinuxSupport::TooOld => SystemCheck::fail(
            "os_too_old",
            format!(
                "当前 Linux 发行版（{display}）低于候选最低要求（{minimum}；Q-01 待确认）；请升级系统后重试"
            ),
        ),
        LinuxSupport::UnsupportedDistro => SystemCheck::fail(
            "unsupported_os",
            format!(
                "当前 Linux 发行版（{display}）不在候选支持列表（{minimum}；Q-01 待确认）"
            ),
        ),
    }
}

/// 当前 OS 版本读取与判定。
#[cfg(target_os = "macos")]
fn detect_os_version() -> (String, SystemCheck) {
    let raw = command_output("sw_vers", &["-productVersion"]).unwrap_or_default();
    let version = raw.trim().to_string();
    let display = if version.is_empty() {
        "unknown".to_string()
    } else {
        version.clone()
    };
    (display, check_macos_version(&version))
}

#[cfg(target_os = "windows")]
fn detect_os_version() -> (String, SystemCheck) {
    // 只读查询注册表；不写注册表、不经过 shell 拼接用户输入。
    let raw = command_output(
        "reg",
        &[
            "query",
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "/v",
            "CurrentBuildNumber",
        ],
    )
    .unwrap_or_default();
    let build = parse_windows_build(&raw);
    let display = match build {
        Some(build) => format!("10.0.{build}"),
        None => "unknown".to_string(),
    };
    (display, check_windows_version(build))
}

#[cfg(target_os = "linux")]
fn detect_os_version() -> (String, SystemCheck) {
    let content = std::fs::read_to_string("/etc/os-release")
        .or_else(|_| std::fs::read_to_string("/usr/lib/os-release"))
        .unwrap_or_default();
    if content.trim().is_empty() {
        return (
            "unknown".to_string(),
            SystemCheck::fail(
                "unsupported_os",
                format!(
                    "无法读取 /etc/os-release，无法确认 Linux 发行版是否受支持（候选支持 {}；Q-01 待确认）",
                    minimum_os_for("linux")
                ),
            ),
        );
    }
    let release = parse_linux_os_release(&content);
    let display = linux_display_version(&release);
    (display, check_linux_release(&release))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn detect_os_version() -> (String, SystemCheck) {
    (
        "unknown".to_string(),
        SystemCheck::fail(
            "unsupported_os",
            format!(
                "当前操作系统不受支持；仅支持 macOS、Windows 与 Linux（候选最低要求：{}；Q-01 待确认）",
                "macOS 12.0 / Windows 10 1809 / Debian 11、Ubuntu 22.04、RHEL 9、Fedora 38"
            ),
        ),
    )
}

/// 系统 WebView 可用性检查。
#[cfg(target_os = "macos")]
fn detect_webview() -> &'static str {
    // WKWebView 随 macOS 系统提供，无需额外运行时。
    "present"
}

#[cfg(target_os = "windows")]
fn detect_webview() -> &'static str {
    if webview2_installed() {
        "present"
    } else {
        "missing"
    }
}

/// 查询 WebView2 Runtime 的注册表客户端键（HKLM WOW6432Node / HKLM / HKCU）。
/// 查询失败（键不存在或 reg 不可用）一律按缺失处理，不自动安装运行时。
#[cfg(target_os = "windows")]
fn webview2_installed() -> bool {
    const WEBVIEW2_CLIENT_GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let keys = [
        format!(r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT_GUID}"),
        format!(r"HKLM\SOFTWARE\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT_GUID}"),
        format!(r"HKCU\Software\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT_GUID}"),
    ];
    keys.iter().any(|key| {
        std::process::Command::new("reg")
            .args(["query", key.as_str(), "/v", "pv"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    })
}

#[cfg(target_os = "linux")]
fn detect_webview() -> &'static str {
    // Linux 上应用能启动即说明 WebKitGTK 已可加载；不在此精确检查版本
    // （见 ADR-006 / Q-01），标记为 unknown，不阻止启动。
    "unknown"
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn detect_webview() -> &'static str {
    "unknown"
}

/// 运行只读命令并返回 stdout 文本；非零退出/启动失败返回 `None`。
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

static PROBE_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// 检查数据目录是否可写：`create_dir_all` + 写探针文件 + 删除探针文件。
///
/// 失败（不存在且无法创建、只读、无权限等）返回 `false`；不自动提权，
/// 由 UI 提示用户通过系统设置授权或选择可写目录后重试。
pub fn check_data_dir_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let unique = PROBE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let probe = dir.join(format!(
        ".auronex-write-probe-{}-{unique}",
        std::process::id()
    ));
    let wrote = std::fs::write(&probe, b"auronex-preflight").is_ok();
    let removed = std::fs::remove_file(&probe).is_ok();
    wrote && removed
}

/// 汇总环境预检结果（纯函数，便于对原因优先级与文案做单测）。
///
/// `reason_code` 取第一个失败项，顺序：OS/版本 → 架构 → 数据目录 → WebView。
fn build_report(
    os: &str,
    os_version: String,
    system: SystemCheck,
    arch: &str,
    data_dir_writable: bool,
    webview: &str,
    minimum_os: String,
) -> EnvironmentReport {
    let mut reason_code: Option<&'static str> = None;
    let mut reason: Option<String> = None;

    if !system.supported {
        reason_code = Some(system.reason_code.unwrap_or("unsupported_os"));
        reason =
            Some(system.reason.unwrap_or_else(|| {
                "当前操作系统不受支持；请使用受支持的系统版本后重试".to_string()
            }));
    } else if arch == "other" {
        reason_code = Some("unsupported_arch");
        reason = Some(
            "当前 CPU 架构不受支持；仅支持 aarch64（ARM64）与 x86_64；请在受支持的设备上运行"
                .to_string(),
        );
    } else if !data_dir_writable {
        reason_code = Some("data_dir_not_writable");
        reason = Some(
            "数据目录不可写；请在系统设置中授予本应用对该目录的读写权限，或选择可写的数据目录后重试（不会自动提权）"
                .to_string(),
        );
    } else if webview == "missing" {
        reason_code = Some("webview_missing");
        reason = Some(
            "未检测到可用的系统 WebView（Windows 需安装 Microsoft Edge WebView2 Runtime）；请手动安装后重试（不会自动安装运行时）"
                .to_string(),
        );
    }

    EnvironmentReport {
        os: os.to_string(),
        os_version,
        arch: arch.to_string(),
        supported: reason_code.is_none(),
        reason_code: reason_code.map(str::to_string),
        reason,
        data_dir_writable,
        webview: webview.to_string(),
        minimum_os,
    }
}

/// 生成当前环境预检报告。每次调用都重新探测：数据目录权限或 WebView
/// 状态变化后，UI 的"重试检查"可立即得到新结果。
pub fn current_report(data_dir: &Path) -> EnvironmentReport {
    let os = current_os();
    let (os_version, system) = detect_os_version();
    let arch = normalize_arch(std::env::consts::ARCH);
    let data_dir_writable = check_data_dir_writable(data_dir);
    let webview = detect_webview();
    let minimum_os = minimum_os_for(os);
    build_report(
        os,
        os_version,
        system,
        &arch,
        data_dir_writable,
        webview,
        minimum_os,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// 测试用唯一临时目录，Drop 时清理（只读权限测试先恢复权限）。
    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "auronex-preflight-test-{}-{label}-{unique}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("测试临时目录可创建");
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                // 递归恢复只读目录的权限，确保清理成功。
                if let Ok(entries) = std::fs::read_dir(&self.path) {
                    for entry in entries.flatten() {
                        if entry.path().is_dir() {
                            let _ = std::fs::set_permissions(
                                entry.path(),
                                std::fs::Permissions::from_mode(0o755),
                            );
                        }
                    }
                }
                let _ =
                    std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o755));
            }
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn assert_report_reason(
        report: &EnvironmentReport,
        expected_code: &str,
        expected_keywords: &[&str],
    ) {
        assert!(!report.supported, "失败场景不应 supported: {report:?}");
        assert_eq!(report.reason_code.as_deref(), Some(expected_code));
        let reason = report.reason.as_deref().expect("失败场景必须有中文原因");
        assert!(!reason.is_empty());
        for keyword in expected_keywords {
            assert!(
                reason.contains(keyword),
                "原因应包含 {keyword:?}，实际：{reason}"
            );
        }
    }

    #[test]
    fn parse_macos_version_accepts_common_forms() {
        assert_eq!(parse_macos_version("14.6"), Some((14, 6)));
        assert_eq!(parse_macos_version("26.6.2"), Some((26, 6)));
        assert_eq!(parse_macos_version("12"), Some((12, 0)));
        assert_eq!(parse_macos_version("12.0"), Some((12, 0)));
        assert_eq!(parse_macos_version(" 15.0.1 \n"), Some((15, 0)));
        assert_eq!(parse_macos_version("14.6\n"), Some((14, 6)));
    }

    #[test]
    fn parse_macos_version_rejects_garbage() {
        for bad in [
            "",
            "   ",
            "abc",
            "14.x",
            "14.",
            ".6",
            "-1.0",
            "14.6 beta",
            "14..6",
        ] {
            assert_eq!(parse_macos_version(bad), None, "应拒绝: {bad:?}");
        }
    }

    #[test]
    fn macos_minimum_boundary() {
        // 候选最低 12.0：11.x 拒绝、12.0 起通过。
        assert!(check_macos_version("11.7.10").reason_code == Some("os_too_old"));
        assert!(check_macos_version("12.0").supported);
        assert!(check_macos_version("12.7.6").supported);
        assert!(check_macos_version("13.0").supported);
        assert!(check_macos_version("14.6").supported);
        assert!(check_macos_version("26.6.2").supported);
        // 无法解析 → 不确认支持，阻止核心连接。
        let check = check_macos_version("unknown");
        assert!(!check.supported);
        assert_eq!(check.reason_code, Some("os_too_old"));
        let reason = check.reason.expect("原因");
        assert!(
            reason.contains("macOS 12.0"),
            "原因应含候选最低版本: {reason}"
        );
        assert!(reason.contains("Q-01"), "原因应标注 Q-01 待确认: {reason}");
    }

    #[test]
    fn parse_windows_build_handles_reg_and_ver_outputs() {
        assert_eq!(parse_windows_build("19045"), Some(19045));
        assert_eq!(parse_windows_build(" 17763 \n"), Some(17763));
        assert_eq!(parse_windows_build("10.0.19045"), Some(19045));
        assert_eq!(
            parse_windows_build("Microsoft Windows [Version 10.0.19045.3803]"),
            Some(19045)
        );
        let reg_output = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\r\n    CurrentBuildNumber    REG_SZ    19045\r\n";
        assert_eq!(parse_windows_build(reg_output), Some(19045));
        let reg_22631 = "    CurrentBuildNumber    REG_SZ    22631";
        assert_eq!(parse_windows_build(reg_22631), Some(22631));
    }

    #[test]
    fn parse_windows_build_rejects_garbage() {
        for bad in [
            "",
            "   ",
            "not a version",
            "CurrentBuildNumber REG_SZ unknown",
            "10.0",
            "abc.def.ghi",
        ] {
            assert_eq!(parse_windows_build(bad), None, "应拒绝: {bad:?}");
        }
    }

    #[test]
    fn windows_minimum_boundary() {
        // 候选最低 build 17763（1809）。
        let too_old = check_windows_version(Some(17762));
        assert!(!too_old.supported);
        assert_eq!(too_old.reason_code, Some("os_too_old"));
        assert!(too_old.reason.expect("原因").contains("17763"));
        assert!(check_windows_version(Some(17763)).supported);
        assert!(check_windows_version(Some(19045)).supported);
        assert!(check_windows_version(Some(22631)).supported);
        let unknown = check_windows_version(None);
        assert!(!unknown.supported);
        assert_eq!(unknown.reason_code, Some("os_too_old"));
    }

    #[test]
    fn parse_linux_os_release_extracts_fields() {
        let content = r#"
# 注释行
NAME="Ubuntu"
VERSION="24.04.1 LTS (Noble Numbat)"
ID=ubuntu
ID_LIKE=debian
PRETTY_NAME="Ubuntu 24.04.1 LTS"
VERSION_ID="24.04"
HOME_URL="https://www.ubuntu.com/"
"#;
        let release = parse_linux_os_release(content);
        assert_eq!(release.id, "ubuntu");
        assert_eq!(release.version_id, "24.04");
        assert_eq!(release.pretty_name, "Ubuntu 24.04.1 LTS");
        assert_eq!(linux_display_version(&release), "ubuntu 24.04");

        // 单引号、无引号、大小写 ID 归一。
        let rhel = parse_linux_os_release(
            "ID='RHEL'\nVERSION_ID=9.4\nPRETTY_NAME='Red Hat Enterprise Linux 9.4'\n",
        );
        assert_eq!(rhel.id, "rhel");
        assert_eq!(rhel.version_id, "9.4");
        assert_eq!(linux_display_version(&rhel), "rhel 9.4");

        let unknown = parse_linux_os_release("PRETTY_NAME=\"Arch Linux\"\nID=arch\n");
        assert_eq!(unknown.id, "arch");
        assert_eq!(unknown.version_id, "");
        assert_eq!(linux_display_version(&unknown), "Arch Linux");

        let empty = parse_linux_os_release("");
        assert_eq!(empty, LinuxRelease::default());
    }

    #[test]
    fn linux_release_support_matrix() {
        // 支持的发行版与最低版本边界（候选值，Q-01）。
        let supported = [
            ("ubuntu", "24.04"),
            ("ubuntu", "22.04"),
            ("ubuntu", "22.10"),
            ("debian", "11"),
            ("debian", "12"),
            ("rhel", "9.0"),
            ("rhel", "9.4"),
            ("fedora", "38"),
            ("fedora", "39"),
            ("fedora", "40"),
        ];
        for (id, version) in supported {
            let release = LinuxRelease {
                id: id.to_string(),
                version_id: version.to_string(),
                pretty_name: String::new(),
            };
            assert_eq!(
                linux_support(&release),
                LinuxSupport::Supported,
                "应支持 {id} {version}"
            );
        }

        let too_old = [
            ("ubuntu", "20.04"),
            ("ubuntu", "21.10"),
            ("debian", "10"),
            ("rhel", "8.9"),
            ("fedora", "37"),
            ("debian", ""),
            ("ubuntu", "unknown"),
        ];
        for (id, version) in too_old {
            let release = LinuxRelease {
                id: id.to_string(),
                version_id: version.to_string(),
                pretty_name: String::new(),
            };
            assert_eq!(
                linux_support(&release),
                LinuxSupport::TooOld,
                "应判版本过低或无法确认: {id} {version}"
            );
        }

        // 未知发行版 → unsupported_os；ID_LIKE 不参与判定。
        let arch = parse_linux_os_release("ID=arch\nID_LIKE=arch\nVERSION_ID=2024.01\n");
        assert_eq!(linux_support(&arch), LinuxSupport::UnsupportedDistro);
        let pop = parse_linux_os_release("ID=pop\nID_LIKE=\"ubuntu debian\"\nVERSION_ID=22.04\n");
        assert_eq!(linux_support(&pop), LinuxSupport::UnsupportedDistro);
    }

    #[test]
    fn linux_release_reason_codes() {
        let unknown = parse_linux_os_release("ID=arch\nPRETTY_NAME=\"Arch Linux\"\n");
        let check = check_linux_release(&unknown);
        assert!(!check.supported);
        assert_eq!(check.reason_code, Some("unsupported_os"));
        let reason = check.reason.expect("原因");
        assert!(
            reason.contains("Arch Linux"),
            "原因应含发行版展示名: {reason}"
        );
        assert!(
            reason.contains("Debian 11"),
            "原因应含候选支持列表: {reason}"
        );

        let old = parse_linux_os_release("ID=ubuntu\nVERSION_ID=\"20.04\"\n");
        let check = check_linux_release(&old);
        assert!(!check.supported);
        assert_eq!(check.reason_code, Some("os_too_old"));
        let reason = check.reason.expect("原因");
        assert!(
            reason.contains("ubuntu 20.04"),
            "原因应含当前版本: {reason}"
        );
        assert!(
            reason.contains("Ubuntu 22.04"),
            "原因应含候选最低版本: {reason}"
        );

        let ok = parse_linux_os_release("ID=ubuntu\nVERSION_ID=\"24.04\"\n");
        assert!(check_linux_release(&ok).supported);
    }

    #[test]
    fn normalize_arch_maps_aliases() {
        for input in ["aarch64", "arm64", "ARM64", " aarch64 "] {
            assert_eq!(normalize_arch(input), "aarch64", "输入 {input:?}");
        }
        for input in ["x86_64", "amd64", "x64", "X86_64", " amd64 "] {
            assert_eq!(normalize_arch(input), "x86_64", "输入 {input:?}");
        }
        for input in ["", "i686", "x86", "riscv64", "unknown", "arm"] {
            assert_eq!(normalize_arch(input), "other", "输入 {input:?}");
        }
    }

    #[test]
    fn data_dir_probe_creates_directory_and_leaves_no_probe() {
        let temp = TempDir::new("writable");
        let target = temp.path.join("nested").join("data");
        assert!(!target.exists());
        assert!(check_data_dir_writable(&target));
        assert!(target.is_dir(), "应创建数据目录");
        let leftovers: Vec<_> = std::fs::read_dir(&target)
            .expect("目录可读")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            leftovers.is_empty(),
            "探针文件必须删除，残留: {leftovers:?}"
        );
    }

    #[test]
    fn data_dir_probe_rejects_path_that_is_a_file() {
        let temp = TempDir::new("is-file");
        let file = temp.path.join("not-a-dir");
        std::fs::write(&file, b"x").expect("写文件");
        assert!(!check_data_dir_writable(&file));
    }

    #[cfg(unix)]
    #[test]
    fn data_dir_probe_rejects_read_only_directory() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new("readonly");
        let locked = temp.path.join("locked");
        std::fs::create_dir_all(&locked).expect("创建子目录");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555))
            .expect("设为只读");
        // 已存在但只读 → 探针写入失败（非 root 用户环境；root 会绕过权限，
        // 此时跳过断言以避免环境差异误报，恢复权限后由 Drop 清理）。
        let writable = check_data_dir_writable(&locked);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755))
            .expect("恢复权限");
        if std::env::var("USER").as_deref() != Ok("root") {
            assert!(!writable, "只读目录必须判定为不可写");
        }
        // 只读父目录下新建子目录同样失败。
        let parent = temp.path.join("ro-parent");
        std::fs::create_dir_all(&parent).expect("创建父目录");
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o555))
            .expect("父目录设为只读");
        let child_result = check_data_dir_writable(&parent.join("child"));
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755))
            .expect("恢复父目录权限");
        if std::env::var("USER").as_deref() != Ok("root") {
            assert!(!child_result, "只读父目录下不能创建数据目录");
        }
    }

    #[test]
    fn build_report_marks_supported_only_when_all_checks_pass() {
        let arch = normalize_arch("aarch64");
        let report = build_report(
            "macos",
            "14.6".to_string(),
            SystemCheck::ok(),
            &arch,
            true,
            "present",
            minimum_os_for("macos"),
        );
        assert!(report.supported);
        assert!(report.reason_code.is_none());
        assert!(report.reason.is_none());
        assert!(report.data_dir_writable);
        assert_eq!(report.os, "macos");
        assert_eq!(report.os_version, "14.6");
        assert_eq!(report.arch, "aarch64");
        assert_eq!(report.webview, "present");
        assert_eq!(report.minimum_os, "macOS 12.0");
    }

    #[test]
    fn build_report_reason_code_follows_failure_priority() {
        // 全部失败 → 先报 OS。
        let report = build_report(
            "macos",
            "11.0".to_string(),
            check_macos_version("11.0"),
            "other",
            false,
            "missing",
            minimum_os_for("macos"),
        );
        assert_report_reason(&report, "os_too_old", &["macOS 12.0", "Q-01"]);

        // 架构失败优先于数据目录与 WebView。
        let report = build_report(
            "macos",
            "14.6".to_string(),
            SystemCheck::ok(),
            "other",
            false,
            "missing",
            minimum_os_for("macos"),
        );
        assert_report_reason(&report, "unsupported_arch", &["aarch64", "x86_64"]);

        // 数据目录失败优先于 WebView；提示经系统设置授权、不自动提权。
        let report = build_report(
            "macos",
            "14.6".to_string(),
            SystemCheck::ok(),
            "x86_64",
            false,
            "missing",
            minimum_os_for("macos"),
        );
        assert_report_reason(
            &report,
            "data_dir_not_writable",
            &["系统设置", "不会自动提权"],
        );

        // 仅 WebView 缺失；提示手动安装、不自动安装运行时。
        let report = build_report(
            "windows",
            "10.0.19045".to_string(),
            SystemCheck::ok(),
            "x86_64",
            true,
            "missing",
            minimum_os_for("windows"),
        );
        assert_report_reason(&report, "webview_missing", &["WebView2", "不会自动安装"]);
        assert_eq!(report.webview, "missing");
        assert!(report.data_dir_writable);
    }

    #[test]
    fn build_report_handles_unknown_os_and_linux() {
        let report = build_report(
            "other",
            "unknown".to_string(),
            SystemCheck::fail("unsupported_os", "当前操作系统不受支持".to_string()),
            "x86_64",
            true,
            "unknown",
            minimum_os_for("other"),
        );
        assert_report_reason(&report, "unsupported_os", &["不受支持"]);
        assert_eq!(report.minimum_os, "不受支持");

        // Linux unknown WebView 不阻止启动（WebKitGTK 不精确检查）。
        let report = build_report(
            "linux",
            "ubuntu 24.04".to_string(),
            SystemCheck::ok(),
            "x86_64",
            true,
            "unknown",
            minimum_os_for("linux"),
        );
        assert!(
            report.supported,
            "Linux webview=unknown 不应阻止启动: {report:?}"
        );
        assert!(report.reason_code.is_none());
        assert_eq!(report.webview, "unknown");
        assert_eq!(
            report.minimum_os,
            "Debian 11 / Ubuntu 22.04 / RHEL 9 / Fedora 38"
        );
    }

    #[test]
    fn environment_report_serializes_camel_case() {
        let report = build_report(
            "windows",
            "10.0.19045".to_string(),
            SystemCheck::ok(),
            "x86_64",
            false,
            "missing",
            minimum_os_for("windows"),
        );
        let json = serde_json::to_value(&report).expect("序列化");
        for key in [
            "os",
            "osVersion",
            "arch",
            "supported",
            "reasonCode",
            "reason",
            "dataDirWritable",
            "webview",
            "minimumOs",
        ] {
            assert!(json.get(key).is_some(), "缺少字段 {key}: {json}");
        }
        assert_eq!(json["dataDirWritable"], false);
        assert_eq!(json["reasonCode"], "data_dir_not_writable");
        assert_eq!(json["minimumOs"], "Windows 10 build 17763（1809）");
    }

    #[test]
    fn current_report_matches_this_platform() {
        let temp = TempDir::new("current");
        let data_dir = temp.path.join("app-data");
        let report = current_report(&data_dir);
        let expected_os = current_os();
        assert_eq!(report.os, expected_os);
        assert_eq!(report.arch, normalize_arch(std::env::consts::ARCH));
        assert!(report.data_dir_writable, "临时数据目录应可写");
        assert!(data_dir.is_dir(), "预检应创建数据目录");
        assert_eq!(report.minimum_os, minimum_os_for(expected_os));
        assert!(!report.os_version.is_empty());
        if cfg!(target_os = "macos") {
            assert_eq!(report.webview, "present");
            assert!(report.supported, "当前 macOS 环境应通过预检: {report:?}");
            assert!(report.reason_code.is_none());
            assert!(parse_macos_version(&report.os_version).is_some());
        }
        if cfg!(target_os = "windows") {
            assert!(matches!(report.webview.as_str(), "present" | "missing"));
        }
        if cfg!(target_os = "linux") {
            assert_eq!(report.webview, "unknown");
        }
    }

    #[cfg(unix)]
    #[test]
    fn current_report_reports_unwritable_data_dir_without_escalation() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new("current-ro");
        let parent = temp.path.join("ro-parent");
        std::fs::create_dir_all(&parent).expect("创建父目录");
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o555))
            .expect("设为只读");
        let report = current_report(&parent.join("app-data"));
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755))
            .expect("恢复父目录权限");
        if std::env::var("USER").as_deref() != Ok("root") {
            assert!(!report.data_dir_writable);
            assert!(!report.supported);
            // 当前平台 OS/版本/架构/WebView 均通过，因此原因应为数据目录不可写。
            assert_eq!(report.reason_code.as_deref(), Some("data_dir_not_writable"));
            let reason = report.reason.expect("原因");
            assert!(reason.contains("系统设置"));
            assert!(reason.contains("不会自动提权"));
        }
    }
}
