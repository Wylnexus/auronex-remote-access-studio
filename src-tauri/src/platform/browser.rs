//! 系统浏览器打开官方链接（PRD §12 / SECURITY §7 / ADR-008 / RT-12-11）。
//!
//! 只接受已通过 [`auronex_core::security::url_policy::validate_external_url`] 的
//! 官方 HTTPS URL：
//! - macOS：`open <url>`
//! - Windows：`rundll32 url.dll,FileProtocolHandler <url>`
//! - Linux：`xdg-open <url>`
//!
//! 直接 `Command::new(program).args(...)` 传参，**不经过 `sh -c` / `cmd /C`**
//! 等 shell，URL 永远作为单个参数传入；命令立即返回，不在 Tauri 命令线程
//! 等待浏览器进程退出（由后台线程回收子进程，避免常驻应用积累僵尸进程）。
//! 不使用内嵌浏览器，也不把 URL 拼进任何脚本或命令行字符串。

use std::process::{Command, Stdio};

use auronex_core::security::url_policy::validate_external_url;

/// 支持的系统浏览器启动平台（仅 macOS / Windows / Linux）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BrowserPlatform {
    MacOs,
    Windows,
    Linux,
}

impl BrowserPlatform {
    /// 当前编译目标对应的平台；其它 Unix 变体不支持，返回 `None`。
    fn current() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(BrowserPlatform::MacOs)
        } else if cfg!(target_os = "windows") {
            Some(BrowserPlatform::Windows)
        } else if cfg!(target_os = "linux") {
            Some(BrowserPlatform::Linux)
        } else {
            None
        }
    }
}

/// 构造（program, args）启动参数；URL 始终是单独一个参数，绝不进入 shell。
fn launch_spec(platform: BrowserPlatform, url: &str) -> (&'static str, Vec<&str>) {
    match platform {
        BrowserPlatform::MacOs => ("open", vec![url]),
        BrowserPlatform::Windows => ("rundll32", vec!["url.dll,FileProtocolHandler", url]),
        BrowserPlatform::Linux => ("xdg-open", vec![url]),
    }
}

/// 在系统默认浏览器中打开一个**已通过官方白名单校验**的 HTTPS URL。
///
/// 返回的错误码：
/// - `url_not_allowed`：URL 未通过 `validate_external_url`（不会启动任何进程）；
/// - `browser_launch_failed`：当前平台不支持或系统浏览器进程启动失败。
///
/// 不等待浏览器退出；不记录 URL 到日志（调用方只记录错误码）。
pub fn open_url_in_system_browser(url: &str) -> Result<(), &'static str> {
    // 校验先于任何进程启动：非法 URL 连 spawn 都不会发生。
    validate_external_url(url).map_err(|_| "url_not_allowed")?;
    let platform = BrowserPlatform::current().ok_or("browser_launch_failed")?;
    let (program, args) = launch_spec(platform, url);
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "browser_launch_failed")?;
    // 不阻塞调用方：后台线程等待子进程退出并回收，避免僵尸进程。
    let _ = std::thread::Builder::new()
        .name("auronex-browser-reaper".to_string())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_no_shell(program: &str, args: &[&str]) {
        let shell_programs = [
            "sh",
            "bash",
            "zsh",
            "dash",
            "fish",
            "cmd",
            "cmd.exe",
            "powershell",
            "pwsh",
            "osascript",
        ];
        assert!(
            !shell_programs.contains(&program),
            "浏览器启动不得经过 shell，实际 program={program}"
        );
        for arg in args {
            assert!(
                !matches!(*arg, "-c" | "/C" | "/c" | "-Command" | "-command"),
                "浏览器启动参数不得包含 shell 命令开关: {arg}"
            );
        }
    }

    #[test]
    fn launch_spec_uses_direct_arguments_without_shell() {
        let url = "https://github.com/Wylnexus/auronex-remote-access-studio/releases";

        let (program, args) = launch_spec(BrowserPlatform::MacOs, url);
        assert_eq!(program, "open");
        assert_eq!(args, vec![url]);
        assert_no_shell(program, &args);

        let (program, args) = launch_spec(BrowserPlatform::Windows, url);
        assert_eq!(program, "rundll32");
        assert_eq!(args, vec!["url.dll,FileProtocolHandler", url]);
        assert_no_shell(program, &args);
        // URL 是独立的第二个参数，不与协议处理器参数拼接。
        assert_eq!(args.len(), 2);
        assert_eq!(args[1], url);

        let (program, args) = launch_spec(BrowserPlatform::Linux, url);
        assert_eq!(program, "xdg-open");
        assert_eq!(args, vec![url]);
        assert_no_shell(program, &args);
    }

    #[test]
    fn invalid_urls_are_rejected_before_launching_anything() {
        // 这些调用只应返回校验错误，绝不能 spawn 任何进程。
        for url in [
            "",
            "http://github.com/Wylnexus/auronex-remote-access-studio",
            "https://github.com.evil.com/Wylnexus/auronex-remote-access-studio",
            "https://user@github.com/Wylnexus/auronex-remote-access-studio",
            "https://github.com:443/Wylnexus/auronex-remote-access-studio",
            "https://github.com/Wylnexus/auronex-remote-access-studio?x=1",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/../evil",
            "https://example.com/",
            "file:///etc/passwd",
        ] {
            assert_eq!(
                open_url_in_system_browser(url),
                Err("url_not_allowed"),
                "非法 URL 必须在启动浏览器前被拒绝: {url:?}"
            );
        }
    }

    #[test]
    fn url_whitelist_codes_flow_through_validation() {
        // 浏览器层不暴露具体拒绝原因，只返回稳定错误码；细节由 url_policy 单测覆盖。
        assert_eq!(
            open_url_in_system_browser("http://github.com/Wylnexus/auronex-remote-access-studio"),
            Err("url_not_allowed")
        );
    }

    #[test]
    fn platform_selection_matches_compile_target() {
        let platform = BrowserPlatform::current().expect("macOS/Windows/Linux 至少一个目标");
        if cfg!(target_os = "macos") {
            assert_eq!(platform, BrowserPlatform::MacOs);
        } else if cfg!(target_os = "windows") {
            assert_eq!(platform, BrowserPlatform::Windows);
        } else if cfg!(target_os = "linux") {
            assert_eq!(platform, BrowserPlatform::Linux);
        }
    }
}
