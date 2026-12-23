//! 外部链接严格白名单（PRD §12 / SECURITY §7 / ADR-008 / RT-12-11）。
//!
//! 仅允许通过系统浏览器打开官方仓库页、官方发布页与官方发布 tag 页，
//! 且全部位于 `https://github.com` 之下、路径精确匹配。解析器为手写实现，
//! 不引入 `url` 依赖，避免宽松解析器接受 userinfo、端口、百分号编码、
//! 非 ASCII 或查询串等绕过白名单的写法。
//!
//! 注意：`OFFICIAL_RELEASE_API_URL`（`api.github.com`）只供前端手动检查更新
//! 使用，**不在**系统浏览器白名单内。

/// 官方仓库页面（候选，Q-06 待确认）。
pub const OFFICIAL_REPO_URL: &str = "https://github.com/Wylnexus/auronex-remote-access-studio";
/// 官方发布页（候选，Q-06 待确认）。
pub const OFFICIAL_RELEASE_PAGE: &str =
    "https://github.com/Wylnexus/auronex-remote-access-studio/releases";
/// 官方更新元数据 API（仅供前端 `fetch`，不用于打开系统浏览器）。
pub const OFFICIAL_RELEASE_API_URL: &str =
    "https://api.github.com/repos/Wylnexus/auronex-remote-access-studio/releases/latest";

/// 外部 URL 最大长度（字节）。超长直接拒绝，避免把任意长输入交给系统。
pub const MAX_URL_LEN: usize = 2048;
/// 发布 tag 最大长度（字节）。
pub const MAX_TAG_LEN: usize = 64;

const ALLOWED_HOST: &str = "github.com";
const REPO_PATH: &str = "/Wylnexus/auronex-remote-access-studio";
const RELEASES_PATH: &str = "/Wylnexus/auronex-remote-access-studio/releases";
const RELEASE_TAG_PREFIX: &str = "/Wylnexus/auronex-remote-access-studio/releases/tag/";

/// 外部 URL 被拒绝的原因分类；`code()` 返回稳定、可记录的短码。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlRejection {
    /// 非法格式：空串、过长、非 ASCII、含空白/控制字符/反斜杠/百分号、缺少协议。
    Invalid,
    /// 非 `https` 协议。
    NotHttps,
    /// 含 userinfo（`@` 前有用户信息）。
    UserInfo,
    /// 显式端口（含 IPv6 字面量在内的 `:`）。
    Port,
    /// 主机不是精确的 `github.com`（大小写不敏感）。
    HostNotAllowed,
    /// 路径不在官方白名单内。
    PathNotAllowed,
    /// 含查询串或片段（`?` / `#`）。
    QueryOrFragment,
}

impl UrlRejection {
    /// 稳定的短原因码（不包含原始 URL，可安全写入日志）。
    pub fn code(self) -> &'static str {
        match self {
            UrlRejection::Invalid => "invalid_url",
            UrlRejection::NotHttps => "not_https",
            UrlRejection::UserInfo => "user_info",
            UrlRejection::Port => "port",
            UrlRejection::HostNotAllowed => "host_not_allowed",
            UrlRejection::PathNotAllowed => "path_not_allowed",
            UrlRejection::QueryOrFragment => "query_or_fragment",
        }
    }
}

/// 校验外部链接是否属于官方白名单。
///
/// 允许（全部为 `https://github.com` 精确路径）：
/// - 官方仓库页：`/Wylnexus/auronex-remote-access-studio`
/// - 官方发布页：`/Wylnexus/auronex-remote-access-studio/releases`
/// - 官方发布 tag 页：`/Wylnexus/auronex-remote-access-studio/releases/tag/<tag>`，
///   其中 `<tag>` 仅允许 `[A-Za-z0-9._-]` 且长度 1..=64。
///
/// 每个路径最多接受一个尾部斜杠；host 大小写不敏感，路径大小写敏感。
/// 其余一律拒绝：`http`、其它域、userinfo、端口、查询串/片段、`..`、
/// 重复斜杠、百分号编码、非 ASCII、空白/控制字符与反斜杠。
pub fn validate_external_url(raw: &str) -> Result<(), UrlRejection> {
    // 1) 基本字符集与长度：仅 ASCII 可见字符；拒绝空白、控制字符、反斜杠、
    //    百分号（防止编码绕过路径/字符检查）。
    if raw.is_empty() || raw.len() > MAX_URL_LEN || !raw.is_ascii() {
        return Err(UrlRejection::Invalid);
    }
    if raw
        .bytes()
        .any(|byte| !(0x21..=0x7e).contains(&byte) || byte == b'\\' || byte == b'%')
    {
        return Err(UrlRejection::Invalid);
    }

    // 2) 查询串/片段一律拒绝（官方页面不需要，且可能被用于绕过路径判断）。
    if raw.contains('?') || raw.contains('#') {
        return Err(UrlRejection::QueryOrFragment);
    }

    // 3) 仅 https。
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err(UrlRejection::Invalid);
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(UrlRejection::NotHttps);
    }
    if rest.is_empty() {
        return Err(UrlRejection::Invalid);
    }

    // 4) authority：拒绝 userinfo/端口，host 必须精确为 github.com。
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if authority.contains('@') {
        return Err(UrlRejection::UserInfo);
    }
    if authority.contains(':') {
        return Err(UrlRejection::Port);
    }
    if authority.is_empty() {
        return Err(UrlRejection::Invalid);
    }
    if !authority.eq_ignore_ascii_case(ALLOWED_HOST) {
        return Err(UrlRejection::HostNotAllowed);
    }

    // 5) 路径：拒绝 `..`（路径穿越）与重复斜杠，再按精确白名单匹配。
    if path.contains("..") || path.contains("//") {
        return Err(UrlRejection::PathNotAllowed);
    }
    let without_trailing_slash = path.strip_suffix('/').unwrap_or(path);
    if without_trailing_slash == REPO_PATH || without_trailing_slash == RELEASES_PATH {
        return Ok(());
    }
    let Some(tag) = path.strip_prefix(RELEASE_TAG_PREFIX) else {
        return Err(UrlRejection::PathNotAllowed);
    };
    let tag = tag.strip_suffix('/').unwrap_or(tag);
    if is_valid_tag(tag) {
        Ok(())
    } else {
        Err(UrlRejection::PathNotAllowed)
    }
}

/// 发布 tag 白名单：1..=64 字节，仅 `[A-Za-z0-9._-]`，不允许 `.` / `..`。
fn is_valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_TAG_LEN
        && tag
            .as_bytes()
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        && tag != "."
        && tag != ".."
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_tag_url(tag: &str) -> String {
        format!("{OFFICIAL_RELEASE_PAGE}/tag/{tag}")
    }

    #[test]
    fn official_urls_are_allowed() {
        assert_eq!(validate_external_url(OFFICIAL_REPO_URL), Ok(()));
        assert_eq!(validate_external_url(OFFICIAL_RELEASE_PAGE), Ok(()));
        for tag in ["v0.1.0", "v1.2.3-rc.1", "release_2026.12", "a", "0"] {
            let url = release_tag_url(tag);
            assert_eq!(validate_external_url(&url), Ok(()), "应允许官方 tag: {url}");
        }
    }

    #[test]
    fn single_trailing_slash_is_accepted() {
        assert_eq!(
            validate_external_url("https://github.com/Wylnexus/auronex-remote-access-studio/"),
            Ok(())
        );
        assert_eq!(
            validate_external_url(
                "https://github.com/Wylnexus/auronex-remote-access-studio/releases/"
            ),
            Ok(())
        );
        assert_eq!(
            validate_external_url(&release_tag_url("v1.0.0/")),
            Ok(()),
            "tag 页单个尾部斜杠允许"
        );
        // 重复斜杠一律拒绝。
        assert_eq!(
            validate_external_url("https://github.com/Wylnexus/auronex-remote-access-studio//"),
            Err(UrlRejection::PathNotAllowed)
        );
    }

    #[test]
    fn host_comparison_is_case_insensitive_but_path_is_case_sensitive() {
        assert_eq!(
            validate_external_url("https://GitHub.COM/Wylnexus/auronex-remote-access-studio"),
            Ok(())
        );
        assert_eq!(
            validate_external_url(
                "https://GITHUB.com/Wylnexus/auronex-remote-access-studio/releases/tag/v1.0.0"
            ),
            Ok(())
        );
        assert_eq!(
            validate_external_url("https://github.com/wylnexus/auronex-remote-access-studio"),
            Err(UrlRejection::PathNotAllowed)
        );
    }

    #[test]
    fn non_https_schemes_are_rejected() {
        assert_eq!(
            validate_external_url("http://github.com/Wylnexus/auronex-remote-access-studio"),
            Err(UrlRejection::NotHttps)
        );
        assert_eq!(
            validate_external_url("ftp://github.com/Wylnexus/auronex-remote-access-studio"),
            Err(UrlRejection::NotHttps)
        );
        assert_eq!(
            validate_external_url("javascript:alert(1)"),
            Err(UrlRejection::Invalid)
        );
        assert_eq!(
            validate_external_url("file:///etc/passwd"),
            Err(UrlRejection::NotHttps)
        );
        assert_eq!(
            validate_external_url("//github.com/Wylnexus/auronex-remote-access-studio"),
            Err(UrlRejection::Invalid)
        );
    }

    #[test]
    fn non_official_hosts_are_rejected() {
        for url in [
            "https://github.com.evil.com/Wylnexus/auronex-remote-access-studio",
            "https://evilgithub.com/Wylnexus/auronex-remote-access-studio",
            "https://api.github.com/repos/Wylnexus/auronex-remote-access-studio/releases/latest",
            "https://github.com.evil.com/Wylnexus/auronex-remote-access-studio/releases",
            "https://example.com/",
        ] {
            assert_eq!(
                validate_external_url(url),
                Err(UrlRejection::HostNotAllowed),
                "应拒绝非官方主机: {url}"
            );
        }
        // API 主机不在系统浏览器白名单内。
        assert_eq!(
            validate_external_url(OFFICIAL_RELEASE_API_URL),
            Err(UrlRejection::HostNotAllowed)
        );
    }

    #[test]
    fn userinfo_and_ports_are_rejected() {
        assert_eq!(
            validate_external_url("https://user@github.com/Wylnexus/auronex-remote-access-studio"),
            Err(UrlRejection::UserInfo)
        );
        assert_eq!(
            validate_external_url(
                "https://github.com@evil.com/Wylnexus/auronex-remote-access-studio"
            ),
            Err(UrlRejection::UserInfo)
        );
        assert_eq!(
            validate_external_url("https://github.com:443/Wylnexus/auronex-remote-access-studio"),
            Err(UrlRejection::Port)
        );
        assert_eq!(
            validate_external_url("https://github.com:8443/Wylnexus/auronex-remote-access-studio"),
            Err(UrlRejection::Port)
        );
        assert_eq!(
            validate_external_url("https://github.com:/Wylnexus/auronex-remote-access-studio"),
            Err(UrlRejection::Port)
        );
    }

    #[test]
    fn query_and_fragment_are_rejected() {
        for url in [
            "https://github.com/Wylnexus/auronex-remote-access-studio?x=1",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases?tab=tags",
            "https://github.com/Wylnexus/auronex-remote-access-studio#readme",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/v1.0.0#assets",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/v1.0.0?download=1",
        ] {
            assert_eq!(
                validate_external_url(url),
                Err(UrlRejection::QueryOrFragment),
                "应拒绝查询串/片段: {url}"
            );
        }
    }

    #[test]
    fn path_traversal_and_non_whitelisted_paths_are_rejected() {
        for url in [
            "https://github.com/Wylnexus/auronex-remote-access-studio/../other",
            "https://github.com/Wylnexus/auronex-remote-access-studio/../../etc/passwd",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/../../evil",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/../../evil",
            "https://github.com/Wylnexus/auronex-remote-access-studio/issues",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/v1.0.0/extra",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/latest",
            "https://github.com/Wylnexus/another-repo",
            "https://github.com/Wylnexus/auronex-remote-access-studio-extra",
            "https://github.com/",
            "https://github.com",
            "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/.hidden/..",
        ] {
            assert!(
                matches!(
                    validate_external_url(url),
                    Err(UrlRejection::PathNotAllowed) | Err(UrlRejection::QueryOrFragment)
                ),
                "应拒绝非白名单路径: {url} -> {:?}",
                validate_external_url(url)
            );
        }
    }

    #[test]
    fn tag_whitelist_is_enforced() {
        // 允许的字符集与边界长度。
        let tag_64 = "a".repeat(MAX_TAG_LEN);
        assert_eq!(validate_external_url(&release_tag_url(&tag_64)), Ok(()));
        let tag_65 = "a".repeat(MAX_TAG_LEN + 1);
        assert_eq!(
            validate_external_url(&release_tag_url(&tag_65)),
            Err(UrlRejection::PathNotAllowed)
        );
        for bad in [
            "v1.0.0 beta",
            "v1.0.0%2f..",
            "v1.0.0@evil",
            "v1/2",
            "v1..2",
            ".",
            "..",
            "v1~2",
            "v1+2",
            "发布",
            "",
        ] {
            let url = release_tag_url(bad);
            assert!(
                validate_external_url(&url).is_err(),
                "应拒绝非法 tag: {bad:?} -> {:?}",
                validate_external_url(&url)
            );
        }
    }

    #[test]
    fn control_characters_whitespace_backslash_and_non_ascii_are_invalid() {
        for url in [
            " https://github.com/Wylnexus/auronex-remote-access-studio",
            "https://github.com/Wylnexus/auronex-remote-access-studio ",
            "https://github.com/Wylnexus/auronex-remote-access-studio\n",
            "https://github.com/Wylnexus/auronex-remote-access-studio\t",
            "https://github.com/Wylnexus/auronex-remote-access-studio\\",
            "https://github.com/Wylnexus/auronex-remote-access-studio/发布",
            "https://github.com/Wylnexus/auronex-remote-access-studio/%2e%2e/evil",
            "",
        ] {
            assert_eq!(
                validate_external_url(url),
                Err(UrlRejection::Invalid),
                "应视为非法格式: {url:?}"
            );
        }
    }

    #[test]
    fn overlength_urls_are_rejected() {
        // 长度上限先于其它检查：超长输入一律 Invalid。
        let long_query = format!(
            "https://github.com/Wylnexus/auronex-remote-access-studio?x={}",
            "a".repeat(MAX_URL_LEN)
        );
        assert_eq!(
            validate_external_url(&long_query),
            Err(UrlRejection::Invalid)
        );
        let too_long = "a".repeat(MAX_URL_LEN + 1);
        assert_eq!(validate_external_url(&too_long), Err(UrlRejection::Invalid));
        // 恰好超过上限的合法结构 URL 也被拒绝。
        let base = "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/";
        let tag = "a".repeat(MAX_URL_LEN - base.len() + 1);
        let over = format!("{base}{tag}");
        assert_eq!(over.len(), MAX_URL_LEN + 1);
        assert_eq!(validate_external_url(&over), Err(UrlRejection::Invalid));
        // 未超长的合法 tag URL 通过。
        let ok = format!("{base}{}", "a".repeat(MAX_TAG_LEN));
        assert!(ok.len() < MAX_URL_LEN);
        assert_eq!(validate_external_url(&ok), Ok(()));
    }

    #[test]
    fn rejection_codes_are_stable_and_distinct() {
        let all = [
            (UrlRejection::Invalid, "invalid_url"),
            (UrlRejection::NotHttps, "not_https"),
            (UrlRejection::UserInfo, "user_info"),
            (UrlRejection::Port, "port"),
            (UrlRejection::HostNotAllowed, "host_not_allowed"),
            (UrlRejection::PathNotAllowed, "path_not_allowed"),
            (UrlRejection::QueryOrFragment, "query_or_fragment"),
        ];
        for (variant, code) in all {
            assert_eq!(variant.code(), code);
        }
    }
}
