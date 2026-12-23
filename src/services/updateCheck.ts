//! 手动检查更新（PRD §12 / RT-12-01~09）。
//!
//! 设计约束（阶段 9 契约 §5.1，Q-06 待确认：先按项目 GitHub 仓库 Releases API）：
//! - 仅由用户显式调用 `checkForUpdate` 时发起请求；无后台检查、无定时器、无缓存；
//! - 只访问官方 GitHub Releases API，且 `redirect: "error"`（比“仅同 origin 重定向”
//!   更严格：任何重定向都直接拒绝）、`cache: "no-store"`；
//! - 8 秒超时（AbortController + 超时竞速）、256 KiB 流式响应上限（超限立即 cancel）；
//! - 响应严格校验：稳定版 SemVer、官方发布页 URL、官方资产下载 URL、字段类型与长度、
//!   资产数量上限；任何不合规响应整份拒绝；
//! - 失败只返回简短中文原因 + 稳定 detailCode；不自动重试、不读缓存；
//! - 不自动下载、安装或回滚：平台资产只用于展示兼容性，不发起任何下载请求。
//!
//! 说明：TLS 证书链/有效期/主机名校验由系统 WebView 的 HTTPS 栈完成（RT-12-02）；
//! 这里通过固定官方 HTTPS 源、不跟随重定向、严格校验响应来收窄信任边界。

/** 官方稳定版发布 API（Q-06 候选：项目 GitHub 仓库 Releases API）。 */
export const OFFICIAL_RELEASE_API_URL =
  "https://api.github.com/repos/Wylnexus/auronex-remote-access-studio/releases/latest";

/** 官方发布页（仅用于展示与用户确认后由系统浏览器打开）。 */
export const OFFICIAL_RELEASE_PAGE =
  "https://github.com/Wylnexus/auronex-remote-access-studio/releases";

/** 官方发布页前缀；发布页必须是该前缀 + `tag/<tag_name>`。 */
export const OFFICIAL_RELEASE_PAGE_PREFIX = `${OFFICIAL_RELEASE_PAGE}/`;

/** 官方资产下载前缀；资产 URL 必须以此开头（仅用于展示，不自动下载）。 */
export const OFFICIAL_RELEASE_DOWNLOAD_PREFIX = `${OFFICIAL_RELEASE_PAGE}/download/`;

/** 响应体字节上限（256 KiB 候选）。 */
export const MAX_RELEASE_RESPONSE_BYTES = 262_144;

/** 单次检查超时（8 s 候选）。 */
export const RELEASE_REQUEST_TIMEOUT_MS = 8_000;

/** 发布说明最大字符数（超过即拒绝，不截断）。 */
export const MAX_RELEASE_NOTES_CHARS = 16_000;

const MAX_TAG_NAME_LENGTH = 64;
const MAX_RELEASE_NAME_LENGTH = 200;
const MAX_PUBLISHED_AT_LENGTH = 40;
const MAX_ASSET_NAME_LENGTH = 200;
const MAX_ASSET_URL_LENGTH = 2048;
const MAX_ASSETS = 100;

/** 平台信息：来自后端环境预检（`EnvironmentReport` 的 os/arch 字段）。 */
export interface UpdatePlatform {
  os: string;
  arch: string;
}

/** 通过校验的发布信息（用于帮助页展示，不包含任何下载动作）。 */
export interface ReleaseInfo {
  /** 去掉前导 `v` 的稳定版 SemVer，例如 `0.2.0`。 */
  version: string;
  /** 原始 tag（可能带前导 `v`）。 */
  tagName: string;
  /** 经校验的官方发布页地址。 */
  releasePageUrl: string;
  /** 发布时间（UTC ISO-8601）；缺省/null 时为 null。 */
  publishedAt: string | null;
  /** 发布说明纯文本（`body`，缺省为空串）；由 UI 以纯文本插入。 */
  notes: string;
  /** 当前平台是否存在匹配的官方安装包资产。 */
  platformCompatible: boolean;
  /** 匹配到的资产文件名；不兼容时为 null。 */
  assetName: string | null;
  /** 展示用平台标签，例如 `macOS（aarch64）DMG`。 */
  platformLabel: string;
}

export type UpdateCheckResult =
  | { kind: "update-available"; currentVersion: string; release: ReleaseInfo }
  | { kind: "up-to-date"; currentVersion: string; release: ReleaseInfo }
  | { kind: "unavailable"; currentVersion: string; reason: string; detailCode: string };

export interface UpdateCheckInput {
  currentVersion: string;
  platform: UpdatePlatform;
  /** 测试/注入用；缺省使用 `globalThis.fetch`。 */
  fetchImpl?: typeof fetch;
  /** 测试用短超时；缺省 `RELEASE_REQUEST_TIMEOUT_MS`。 */
  timeoutMs?: number;
}

/** 已校验的资产（只保留展示所需字段）。 */
export interface ReleaseAsset {
  name: string;
  browserDownloadUrl: string;
}

/** 平台资产解析结果。 */
export interface PlatformAssetResolution {
  compatible: boolean;
  assetName: string | null;
  platformLabel: string;
}

/** `validateReleasePayload` 的失败结果。 */
export interface ReleaseValidationFailure {
  ok: false;
  detailCode: string;
  reason: string;
}

export type ReleaseValidation =
  | { ok: true; release: ReleaseInfo }
  | ReleaseValidationFailure;

/** 内部失败载体：detailCode + 用户可见简短原因。 */
class UpdateCheckError extends Error {
  readonly detailCode: string;
  readonly reason: string;

  constructor(detailCode: string, reason: string) {
    super(reason);
    this.name = "UpdateCheckError";
    this.detailCode = detailCode;
    this.reason = reason;
  }
}

const fail = (detailCode: string, reason: string): ReleaseValidationFailure => ({
  ok: false,
  detailCode,
  reason,
});

/**
 * 解析稳定版 SemVer：仅接受 `X.Y.Z`（不允许前导 `v`、前导零、负号、预发布或构建元数据）。
 * 调用处负责按需剥离前导 `v`（例如发布 tag）。
 */
export function parseSemver(value: string): [number, number, number] | null {
  if (typeof value !== "string") return null;
  // 每段最多 15 位十进制数字，确保 Number 结果处于安全整数范围（< 2^53）。
  const match = /^(0|[1-9]\d{0,14})\.(0|[1-9]\d{0,14})\.(0|[1-9]\d{0,14})$/.exec(value);
  if (!match) return null;
  const major = Number(match[1]);
  const minor = Number(match[2]);
  const patch = Number(match[3]);
  if (
    !Number.isSafeInteger(major) ||
    !Number.isSafeInteger(minor) ||
    !Number.isSafeInteger(patch)
  ) {
    return null;
  }
  return [major, minor, patch];
}

/**
 * 比较两个稳定版 SemVer：a > b 返回 1，a < b 返回 -1，相等返回 0。
 * 非法版本直接抛错（调用方在调用前必须已用 `parseSemver` 校验）。
 */
export function compareSemver(a: string, b: string): number {
  const left = parseSemver(a);
  const right = parseSemver(b);
  if (!left || !right) {
    throw new Error("compareSemver requires stable X.Y.Z versions");
  }
  for (let index = 0; index < 3; index += 1) {
    if (left[index] !== right[index]) return left[index] > right[index] ? 1 : -1;
  }
  return 0;
}

interface KnownOsInfo {
  os: "macos" | "windows" | "linux";
  label: string;
  defaultFormat: string;
}

function normalizeOs(os: string): KnownOsInfo | null {
  const value = typeof os === "string" ? os.trim().toLowerCase() : "";
  if (value === "macos" || value === "darwin" || value === "mac") {
    return { os: "macos", label: "macOS", defaultFormat: "DMG" };
  }
  if (value === "windows" || value === "win32" || value === "win") {
    return { os: "windows", label: "Windows", defaultFormat: "MSI" };
  }
  if (value === "linux") {
    return { os: "linux", label: "Linux", defaultFormat: "DEB/RPM" };
  }
  return null;
}

/** 归一化架构：返回 `aarch64` / `x86_64`，未知返回 null。 */
function normalizeArch(arch: string): "aarch64" | "x86_64" | null {
  const value = typeof arch === "string" ? arch.trim().toLowerCase() : "";
  if (value === "aarch64" || value === "arm64") return "aarch64";
  if (value === "x86_64" || value === "amd64" || value === "x64") return "x86_64";
  return null;
}

/** 展示用架构标签：未知/`other` 统一显示“未知”，避免把内部占位值直接暴露给用户。 */
function archLabel(arch: string): string {
  const normalized = normalizeArch(arch);
  if (normalized) return normalized;
  const raw = typeof arch === "string" ? arch.trim() : "";
  if (!raw || raw.toLowerCase() === "other" || raw.toLowerCase() === "unknown") return "未知";
  return raw;
}

/** 判断资产文件名中是否出现任何架构标记（用于 Windows “无 arch 标记”规则）。 */
const ARCH_MARKERS = [
  "aarch64",
  "arm64",
  "arm",
  "x86_64",
  "amd64",
  "x64",
  "x86",
  "win32",
  "i386",
  "i686",
  "ia32",
] as const;

function hasAnyArchMarker(lowerName: string): boolean {
  return ARCH_MARKERS.some((marker) => lowerName.includes(marker));
}

interface AssetMatch {
  assetName: string;
  format: string;
}

/**
 * 平台资产匹配矩阵（RT-12-07，纯函数）：
 * - macOS：`.dmg`；`aarch64`/`arm64` 匹配 `aarch64`/`arm64`；`x86_64` 匹配 `x64`/`x86_64`/`amd64`；
 * - Windows：`.msi`；仅 `x86_64` 目标，匹配 `x64`/`x86_64`/`amd64` 或无任何架构标记；
 * - Linux：`.deb` 或 `.rpm`；仅 `x86_64` 目标，匹配 `x86_64`/`amd64`；
 * - 未知 os/arch 或不匹配 → 不兼容。
 *
 * 只读取资产 `name`，不访问网络、不下载；参数类型兼容原始 GitHub 资产对象与已校验资产。
 */
function matchPlatformAsset(
  info: KnownOsInfo,
  arch: "aarch64" | "x86_64" | null,
  assets: readonly { name?: unknown }[],
): AssetMatch | null {
  if (!arch) return null;
  for (const candidate of assets) {
    if (!candidate || typeof candidate.name !== "string") continue;
    const assetName = candidate.name;
    if (!assetName) continue;
    const lower = assetName.toLowerCase();
    if (info.os === "macos") {
      if (!lower.endsWith(".dmg")) continue;
      if (arch === "aarch64" && (lower.includes("aarch64") || lower.includes("arm64"))) {
        return { assetName, format: "DMG" };
      }
      if (
        arch === "x86_64" &&
        (lower.includes("x64") || lower.includes("x86_64") || lower.includes("amd64"))
      ) {
        return { assetName, format: "DMG" };
      }
    } else if (info.os === "windows") {
      if (arch !== "x86_64" || !lower.endsWith(".msi")) continue;
      if (lower.includes("x64") || lower.includes("x86_64") || lower.includes("amd64")) {
        return { assetName, format: "MSI" };
      }
      // 无架构标记的 MSI 视为通用 x64 安装包；带其它架构标记（arm64 等）则不兼容。
      if (!hasAnyArchMarker(lower)) return { assetName, format: "MSI" };
    } else {
      if (arch !== "x86_64") continue;
      const isDeb = lower.endsWith(".deb");
      const isRpm = lower.endsWith(".rpm");
      if (!isDeb && !isRpm) continue;
      if (lower.includes("x86_64") || lower.includes("amd64")) {
        return { assetName, format: isDeb ? "DEB" : "RPM" };
      }
    }
  }
  return null;
}

/**
 * 解析当前平台的安装包兼容性并生成展示标签。
 * 资产只用于判断“是否有当前平台可用的官方安装包”，绝不触发下载。
 */
export function resolvePlatformAsset(
  os: string,
  arch: string,
  assets: readonly { name?: unknown }[],
): PlatformAssetResolution {
  const list = Array.isArray(assets) ? assets : [];
  const knownOs = normalizeOs(os);
  const normalizedArch = normalizeArch(arch);
  if (!knownOs) {
    return {
      compatible: false,
      assetName: null,
      platformLabel: `未知平台（${archLabel(arch)}）`,
    };
  }
  const match = normalizedArch ? matchPlatformAsset(knownOs, normalizedArch, list) : null;
  const baseLabel = `${knownOs.label}（${archLabel(arch)}）`;
  if (!match) {
    return {
      compatible: false,
      assetName: null,
      platformLabel: `${baseLabel}${knownOs.defaultFormat}`,
    };
  }
  return {
    compatible: true,
    assetName: match.assetName,
    platformLabel: `${baseLabel}${match.format}`,
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** UTC ISO-8601 时间戳（GitHub Releases 的 `published_at` 形式），长度另由调用处限制。 */
function isIsoTimestamp(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,9})?(?:Z|[+-]\d{2}:\d{2})$/.test(value)) {
    return false;
  }
  return Number.isFinite(Date.parse(value));
}

/** 资产 URL：必须位于官方仓库的 `releases/download/` 前缀下，且不含空白/控制字符/反斜杠/`..`。 */
function isOfficialAssetUrl(url: string): boolean {
  if (!url.startsWith(OFFICIAL_RELEASE_DOWNLOAD_PREFIX)) return false;
  const remainder = url.slice(OFFICIAL_RELEASE_DOWNLOAD_PREFIX.length);
  if (remainder.length === 0) return false;
  if (/[\s\u0000-\u001f\u007f\\]/.test(url)) return false;
  if (remainder.split("/").some((segment) => segment === ".." || segment === ".")) return false;
  return true;
}

/**
 * 严格校验 GitHub Releases `latest` 响应（纯函数，导出以便单测）。
 *
 * 校验顺序：对象 → 稳定版标记（`prerelease === false` 且 `draft === false`）→
 * `tag_name` → 官方发布页 `html_url` → `name` / `body` / `published_at` →
 * `assets`（数组、上限、逐项 name/URL）→ 平台兼容性。
 * 任何一项失败都整份拒绝，并返回稳定 `detailCode` 与简短中文原因。
 */
export function validateReleasePayload(raw: unknown, platform: UpdatePlatform): ReleaseValidation {
  if (!isRecord(raw)) return fail("invalid_payload", "响应格式无效");

  // 仅接受稳定版：GitHub 的 prerelease/draft 必须显式为 false，缺失或其它类型都拒绝。
  if (raw.prerelease !== false || raw.draft !== false) {
    return fail("not_stable", "响应不是稳定版发布");
  }

  const rawTag = raw.tag_name;
  if (typeof rawTag !== "string" || rawTag.length < 1 || rawTag.length > MAX_TAG_NAME_LENGTH) {
    return fail("invalid_tag", "响应版本号无效");
  }
  if (!/^v?\d+\.\d+\.\d+$/.test(rawTag)) {
    return fail("invalid_tag", "响应版本号无效");
  }
  const hasLeadingV = rawTag.startsWith("v");
  const version = hasLeadingV ? rawTag.slice(1) : rawTag;
  if (parseSemver(version) === null) {
    return fail("invalid_tag", "响应版本号无效");
  }

  const tagName = rawTag;
  const expectedReleasePage = `${OFFICIAL_RELEASE_PAGE}/tag/${tagName}`;
  if (raw.html_url !== expectedReleasePage) {
    return fail("release_url_not_official", "发布页地址不是官方地址");
  }

  const rawName = raw.name;
  if (rawName !== undefined && rawName !== null) {
    if (typeof rawName !== "string" || rawName.length > MAX_RELEASE_NAME_LENGTH) {
      return fail("invalid_payload", "响应格式无效");
    }
  }

  const rawBody = raw.body;
  if (rawBody !== undefined && rawBody !== null && typeof rawBody !== "string") {
    return fail("invalid_payload", "响应格式无效");
  }
  if (typeof rawBody === "string" && rawBody.length > MAX_RELEASE_NOTES_CHARS) {
    return fail("notes_too_long", "发布说明过长，已拒绝");
  }
  const notes = typeof rawBody === "string" ? rawBody : "";

  const rawPublishedAt = raw.published_at;
  let publishedAt: string | null = null;
  if (rawPublishedAt !== undefined && rawPublishedAt !== null) {
    if (
      typeof rawPublishedAt !== "string" ||
      rawPublishedAt.length < 1 ||
      rawPublishedAt.length > MAX_PUBLISHED_AT_LENGTH ||
      !isIsoTimestamp(rawPublishedAt)
    ) {
      return fail("invalid_payload", "响应格式无效");
    }
    publishedAt = rawPublishedAt;
  }

  const rawAssets = raw.assets;
  if (!Array.isArray(rawAssets)) return fail("invalid_payload", "响应格式无效");
  if (rawAssets.length > MAX_ASSETS) {
    return fail("too_many_assets", "响应包含过多安装包，已拒绝");
  }
  const assets: ReleaseAsset[] = [];
  for (const rawAsset of rawAssets) {
    if (!isRecord(rawAsset)) return fail("invalid_payload", "响应格式无效");
    const assetName = rawAsset.name;
    if (
      typeof assetName !== "string" ||
      assetName.length < 1 ||
      assetName.length > MAX_ASSET_NAME_LENGTH
    ) {
      return fail("invalid_payload", "响应格式无效");
    }
    const assetUrl = rawAsset.browser_download_url;
    if (typeof assetUrl !== "string" || assetUrl.length > MAX_ASSET_URL_LENGTH) {
      return fail("asset_url_not_official", "安装包地址不是官方地址");
    }
    if (!isOfficialAssetUrl(assetUrl)) {
      return fail("asset_url_not_official", "安装包地址不是官方地址");
    }
    assets.push({ name: assetName, browserDownloadUrl: assetUrl });
  }

  const safePlatform: UpdatePlatform = {
    os: typeof platform?.os === "string" ? platform.os : "",
    arch: typeof platform?.arch === "string" ? platform.arch : "",
  };
  const resolution = resolvePlatformAsset(safePlatform.os, safePlatform.arch, assets);

  return {
    ok: true,
    release: {
      version,
      tagName,
      releasePageUrl: expectedReleasePage,
      publishedAt,
      notes,
      platformCompatible: resolution.compatible,
      assetName: resolution.assetName,
      platformLabel: resolution.platformLabel,
    },
  };
}

const textDecoder = new TextDecoder("utf-8", { fatal: true });

function decodeUtf8(bytes: Uint8Array): string {
  try {
    return textDecoder.decode(bytes);
  } catch {
    throw new UpdateCheckError("invalid_json", "响应格式无效");
  }
}

/**
 * 受限读取响应体：优先流式逐块读取并累计字节数，超过 256 KiB 立即 cancel 并拒绝；
 * 无 body 时退回 `text()` 并校验 UTF-8 字节长度。读取失败/编码非法均按“响应格式无效”拒绝。
 */
async function readLimitedBody(response: Response): Promise<string> {
  const body = response.body;
  if (body && typeof body.getReader === "function") {
    const reader = body.getReader();
    const chunks: Uint8Array[] = [];
    let total = 0;
    let emptyChunks = 0;
    let finished = false;
    try {
      for (;;) {
        let step: ReadableStreamReadResult<Uint8Array>;
        try {
          step = await reader.read();
        } catch {
          throw new UpdateCheckError("invalid_json", "响应格式无效");
        }
        if (step.done) {
          finished = true;
          break;
        }
        const chunk = step.value;
        if (!(chunk instanceof Uint8Array)) {
          throw new UpdateCheckError("invalid_json", "响应格式无效");
        }
        if (chunk.byteLength === 0) {
          // 防御无限空块流导致空转；正常响应流不会持续产出空块。
          emptyChunks += 1;
          if (emptyChunks > 1_000) {
            throw new UpdateCheckError("invalid_json", "响应格式无效");
          }
          continue;
        }
        total += chunk.byteLength;
        if (total > MAX_RELEASE_RESPONSE_BYTES) {
          // 超过上限立即停止读取并释放流，不再等待剩余数据。
          try {
            await reader.cancel();
          } catch {
            /* 取消失败不影响拒绝结果 */
          }
          throw new UpdateCheckError("response_too_large", "响应过大，已拒绝");
        }
        chunks.push(chunk);
      }
    } finally {
      if (!finished) {
        try {
          void Promise.resolve(reader.cancel()).catch(() => {});
        } catch {
          /* 忽略取消失败 */
        }
      }
    }
    const bytes = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
      bytes.set(chunk, offset);
      offset += chunk.byteLength;
    }
    return decodeUtf8(bytes);
  }

  if (typeof response.text === "function") {
    let text: string;
    try {
      text = await response.text();
    } catch {
      throw new UpdateCheckError("invalid_json", "响应格式无效");
    }
    const size = new TextEncoder().encode(text).byteLength;
    if (size > MAX_RELEASE_RESPONSE_BYTES) {
      throw new UpdateCheckError("response_too_large", "响应过大，已拒绝");
    }
    return text;
  }

  throw new UpdateCheckError("invalid_json", "响应格式无效");
}

function resolveTimeoutMs(requested: number | undefined): number {
  if (typeof requested === "number" && Number.isFinite(requested) && requested > 0) {
    return requested;
  }
  return RELEASE_REQUEST_TIMEOUT_MS;
}

/**
 * 手动检查官方稳定版更新。
 *
 * 每次调用只发起一次真实 `fetch`（不重试、不读缓存）。所有失败都归并为
 * `{ kind: "unavailable", reason, detailCode }`，不抛出异常，不影响应用其它功能。
 */
export async function checkForUpdate(input: UpdateCheckInput): Promise<UpdateCheckResult> {
  const currentVersion =
    typeof input?.currentVersion === "string" ? input.currentVersion : "";
  const platform: UpdatePlatform = {
    os: typeof input?.platform?.os === "string" ? input.platform.os : "",
    arch: typeof input?.platform?.arch === "string" ? input.platform.arch : "",
  };
  const unavailable = (detailCode: string, reason: string): UpdateCheckResult => ({
    kind: "unavailable",
    currentVersion,
    reason,
    detailCode,
  });

  // 当前版本非法时不发起任何网络请求（fail closed）。
  if (parseSemver(currentVersion) === null) {
    return unavailable("invalid_current_version", "当前版本信息无效");
  }

  const fetchImpl =
    typeof input?.fetchImpl === "function"
      ? input.fetchImpl
      : typeof globalThis.fetch === "function"
        ? globalThis.fetch.bind(globalThis)
        : undefined;
  if (!fetchImpl) {
    return unavailable("network", "无法连接官方更新服务");
  }

  const timeoutMs = resolveTimeoutMs(input.timeoutMs);
  const controller = new AbortController();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let timedOut = false;
  let timeoutFailure: UpdateCheckError | null = null;

  const timeoutPromise = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(() => {
      timedOut = true;
      timeoutFailure = new UpdateCheckError("timeout", "检查更新超时");
      // 先中止底层请求/流读取，再拒绝超时；两者任一先完成都映射为 timeout。
      try {
        controller.abort();
      } catch {
        /* abort 失败不影响超时结果 */
      }
      reject(timeoutFailure);
    }, timeoutMs);
  });

  const perform = async (): Promise<UpdateCheckResult> => {
    let response: Response;
    try {
      response = await fetchImpl(OFFICIAL_RELEASE_API_URL, {
        method: "GET",
        redirect: "error",
        cache: "no-store",
        signal: controller.signal,
        headers: { Accept: "application/vnd.github+json" },
      });
    } catch (error) {
      throw mapFetchError(error);
    }
    if (timedOut) throw timeoutFailure ?? new UpdateCheckError("timeout", "检查更新超时");
    if (!response || typeof response !== "object") {
      throw new UpdateCheckError("network", "无法连接官方更新服务");
    }

    // 绝不接受被重定向后的响应：`redirect: "error"` 下正常不会出现，
    // 这里对忽略该选项或经由代理/缓存返回的响应再做一次防御。
    const finalUrl = typeof response.url === "string" ? response.url : "";
    if (
      response.redirected === true ||
      response.type === "opaqueredirect" ||
      (finalUrl !== "" && finalUrl !== OFFICIAL_RELEASE_API_URL)
    ) {
      throw new UpdateCheckError("redirect_rejected", "已拒绝更新服务重定向");
    }

    const status = typeof response.status === "number" ? response.status : 0;
    // 任何 3xx 都按重定向拒绝（`redirect: "error"` 下正常不会到达这里，作防御）。
    if (status >= 300 && status < 400) {
      throw new UpdateCheckError("redirect_rejected", "已拒绝更新服务重定向");
    }
    if (status === 404) {
      throw new UpdateCheckError("not_found", "官方尚未发布稳定版本");
    }
    if (status === 403 || status === 429) {
      throw new UpdateCheckError("rate_limited", "更新服务暂时不可用，请稍后再试");
    }
    if (status !== 200) {
      throw new UpdateCheckError("http_status", "更新服务返回异常状态");
    }

    const text = await readLimitedBody(response);
    if (timedOut) throw timeoutFailure ?? new UpdateCheckError("timeout", "检查更新超时");

    let raw: unknown;
    try {
      raw = JSON.parse(text);
    } catch {
      throw new UpdateCheckError("invalid_json", "响应格式无效");
    }

    const validation = validateReleasePayload(raw, platform);
    if (!validation.ok) {
      throw new UpdateCheckError(validation.detailCode, validation.reason);
    }
    const release = validation.release;

    let comparison: number;
    try {
      comparison = compareSemver(release.version, currentVersion);
    } catch {
      // 理论上不可达：release.version 与 currentVersion 均已通过 parseSemver。
      return unavailable("invalid_current_version", "当前版本信息无效");
    }
    if (comparison > 0) {
      return { kind: "update-available", currentVersion, release };
    }
    return { kind: "up-to-date", currentVersion, release };
  };

  try {
    return await Promise.race([perform(), timeoutPromise]);
  } catch (error) {
    if (timedOut) {
      return unavailable("timeout", "检查更新超时");
    }
    if (error instanceof UpdateCheckError) {
      return unavailable(error.detailCode, error.reason);
    }
    return unavailable("network", "无法连接官方更新服务");
  } finally {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
  }
}

/**
 * `fetch` 拒绝时的错误归因（尽力而为）：
 * - 含 redirect 语义的错误（浏览器在 `redirect: "error"` 下拒绝重定向时的拒绝）→ redirect_rejected；
 * - 其余（DNS/连接失败/TLS 失败/超时中止/离线等）→ network。
 *
 * 安全上不依赖此归因：`redirect: "error"` 保证请求绝不跟随重定向；响应侧还会检查
 * `redirected` / `type === "opaqueredirect"` / 最终 URL / 3xx 状态码。不同 WebView
 * 对“重定向被 redirect:error 拒绝”的拒绝文案可能不含 redirect 字样，此时按 network
 * 展示简短原因（两者都不会跟随重定向，也不影响后续手动重试）。
 */
function mapFetchError(error: unknown): UpdateCheckError {
  const message =
    error instanceof Error
      ? `${error.name} ${error.message}`
      : typeof error === "string"
        ? error
        : "";
  if (/redirect/i.test(message)) {
    return new UpdateCheckError("redirect_rejected", "已拒绝更新服务重定向");
  }
  return new UpdateCheckError("network", "无法连接官方更新服务");
}
