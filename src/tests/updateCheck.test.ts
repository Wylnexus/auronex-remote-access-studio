import { afterEach, describe, expect, it, vi } from "vitest";
import {
  MAX_RELEASE_NOTES_CHARS,
  MAX_RELEASE_RESPONSE_BYTES,
  OFFICIAL_RELEASE_API_URL,
  OFFICIAL_RELEASE_DOWNLOAD_PREFIX,
  OFFICIAL_RELEASE_PAGE,
  OFFICIAL_RELEASE_PAGE_PREFIX,
  RELEASE_REQUEST_TIMEOUT_MS,
  checkForUpdate,
  compareSemver,
  parseSemver,
  resolvePlatformAsset,
  validateReleasePayload,
  type ReleaseInfo,
  type UpdateCheckResult,
  type UpdatePlatform,
} from "../services/updateCheck";

// 所有测试只使用 mock fetch 与 Node 24 内置 Response/ReadableStream，绝不访问真实网络。
// 时间超时测试使用 20ms 短超时，避免拖慢测试；实现会在 finally 中清理定时器。

const PLATFORM: UpdatePlatform = { os: "macos", arch: "aarch64" };
const DEFAULT_TAG = "v0.2.0";

type FetchHandler = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;

function makeFetch(handler: FetchHandler) {
  const fetchMock = vi.fn(handler);
  return { fetchMock, fetchImpl: fetchMock as unknown as typeof fetch };
}

function payloadFor(tag = DEFAULT_TAG, overrides: Record<string, unknown> = {}): Record<string, unknown> {
  const version = tag.startsWith("v") ? tag.slice(1) : tag;
  return {
    tag_name: tag,
    name: `Auronex ${version}`,
    body: "发布说明：修复若干问题\n- 手动检查更新",
    published_at: "2026-12-01T08:00:00Z",
    html_url: `${OFFICIAL_RELEASE_PAGE}/tag/${tag}`,
    prerelease: false,
    draft: false,
    assets: [
      {
        name: `Auronex_${version}_aarch64.dmg`,
        browser_download_url: `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}${tag}/Auronex_${version}_aarch64.dmg`,
      },
    ],
    ...overrides,
  };
}

function jsonResponse(payload: unknown, init: ResponseInit = {}): Response {
  return new Response(JSON.stringify(payload), {
    status: 200,
    headers: { "content-type": "application/json" },
    ...init,
  });
}

function expectUnavailable(result: UpdateCheckResult, detailCode: string, reason?: string): void {
  expect(result.kind).toBe("unavailable");
  if (result.kind !== "unavailable") throw new Error("expected unavailable result");
  expect(result.detailCode).toBe(detailCode);
  expect(result.reason.length).toBeGreaterThan(0);
  expect(result.reason.length).toBeLessThanOrEqual(40);
  if (reason !== undefined) expect(result.reason).toBe(reason);
}

function expectAvailable(result: UpdateCheckResult, kind: "update-available" | "up-to-date"): ReleaseInfo {
  expect(result.kind).toBe(kind);
  if (result.kind !== kind) throw new Error(`expected ${kind}`);
  return result.release;
}

function chunkedStream(data: Uint8Array, chunkSize: number): ReadableStream<Uint8Array> {
  let offset = 0;
  return new ReadableStream<Uint8Array>({
    pull(controller) {
      if (offset >= data.byteLength) {
        controller.close();
        return;
      }
      const end = Math.min(offset + chunkSize, data.byteLength);
      controller.enqueue(data.slice(offset, end));
      offset = end;
      if (offset >= data.byteLength) controller.close();
    },
  });
}

/** 无限产出空白块的流：用于验证“逐块累计超过 256 KiB 立即 cancel”，并记录 cancel 调用。 */
function infiniteStream(chunkSize: number, onCancel: () => void): ReadableStream<Uint8Array> {
  const chunk = new Uint8Array(chunkSize).fill(0x20);
  return new ReadableStream<Uint8Array>({
    pull(controller) {
      controller.enqueue(chunk);
    },
    cancel() {
      onCancel();
    },
  });
}

/** 构造字节长度恰好为 targetBytes 的合法 JSON（全 ASCII，字符数 = 字节数）。 */
function asciiPayloadOfSize(targetBytes: number): string {
  const base = payloadFor(DEFAULT_TAG, {
    name: "Auronex",
    body: "notes",
    assets: [],
    padding: "",
  });
  const baseLength = JSON.stringify(base).length;
  const fill = targetBytes - baseLength;
  if (fill < 0) throw new Error("target too small");
  return JSON.stringify(
    payloadFor(DEFAULT_TAG, {
      name: "Auronex",
      body: "notes",
      assets: [],
      padding: "x".repeat(fill),
    }),
  );
}

afterEach(() => {
  vi.useRealTimers();
});

// ---------------------------------------------------------------- 常量与 SemVer

describe("官方源常量与请求限制（RT-12-01/05，Q-06 候选）", () => {
  it("固定官方 API、发布页与资产前缀，且均为官方 HTTPS 地址", () => {
    expect(OFFICIAL_RELEASE_API_URL).toBe(
      "https://api.github.com/repos/Wylnexus/auronex-remote-access-studio/releases/latest",
    );
    expect(OFFICIAL_RELEASE_PAGE).toBe(
      "https://github.com/Wylnexus/auronex-remote-access-studio/releases",
    );
    expect(OFFICIAL_RELEASE_PAGE_PREFIX).toBe(
      "https://github.com/Wylnexus/auronex-remote-access-studio/releases/",
    );
    expect(OFFICIAL_RELEASE_DOWNLOAD_PREFIX).toBe(
      "https://github.com/Wylnexus/auronex-remote-access-studio/releases/download/",
    );
    expect(OFFICIAL_RELEASE_DOWNLOAD_PREFIX.startsWith(OFFICIAL_RELEASE_PAGE_PREFIX)).toBe(true);
    expect(MAX_RELEASE_RESPONSE_BYTES).toBe(262_144);
    expect(RELEASE_REQUEST_TIMEOUT_MS).toBe(8_000);
    expect(MAX_RELEASE_NOTES_CHARS).toBe(16_000);
  });
});

describe("parseSemver（仅稳定版 X.Y.Z）", () => {
  it("接受合法稳定版并返回数值三元组", () => {
    expect(parseSemver("0.0.0")).toEqual([0, 0, 0]);
    expect(parseSemver("0.1.0")).toEqual([0, 1, 0]);
    expect(parseSemver("1.2.3")).toEqual([1, 2, 3]);
    expect(parseSemver("10.20.30")).toEqual([10, 20, 30]);
    expect(parseSemver("999999999999999.0.0")).toEqual([999999999999999, 0, 0]);
  });

  it.each([
    "v1.2.3",
    "V1.2.3",
    "1.2",
    "1.2.3.4",
    "01.2.3",
    "1.02.3",
    "1.2.03",
    "00.0.0",
    "-1.2.3",
    "1.-2.3",
    "1.2.3-beta.1",
    "1.2.3+build.5",
    "1.2.3-rc.1+build",
    " 1.2.3",
    "1.2.3 ",
    "1.2.3\n",
    "",
    "1.2.x",
    "1..3",
    "a.b.c",
    "1e2.0.0",
    "1000000000000000.0.0",
    "1.2.3 / 1.2.4",
  ])("拒绝非法版本 %j", (value) => {
    expect(parseSemver(value)).toBeNull();
  });

  it("非字符串输入返回 null（运行时防御）", () => {
    expect(parseSemver(undefined as unknown as string)).toBeNull();
    expect(parseSemver(123 as unknown as string)).toBeNull();
    expect(parseSemver(null as unknown as string)).toBeNull();
  });
});

describe("compareSemver", () => {
  it("相等返回 0", () => {
    expect(compareSemver("0.1.0", "0.1.0")).toBe(0);
    expect(compareSemver("1.2.3", "1.2.3")).toBe(0);
  });

  it("按数值比较 major/minor/patch，而非字典序", () => {
    expect(compareSemver("1.10.0", "1.9.0")).toBe(1);
    expect(compareSemver("1.9.0", "1.10.0")).toBe(-1);
    expect(compareSemver("2.0.0", "1.99.99")).toBe(1);
    expect(compareSemver("0.2.0", "0.1.0")).toBe(1);
    expect(compareSemver("0.1.0", "0.2.0")).toBe(-1);
    expect(compareSemver("1.0.1", "1.0.0")).toBe(1);
    expect(compareSemver("1.0.0", "1.0.1")).toBe(-1);
  });

  it("非法版本抛错（调用方必须先校验）", () => {
    expect(() => compareSemver("bad", "1.0.0")).toThrow();
    expect(() => compareSemver("1.0.0", "v1.0.0")).toThrow();
    expect(() => compareSemver("1.2", "1.2.0")).toThrow();
  });
});

// ---------------------------------------------------------------- 严格 schema 校验

describe("validateReleasePayload 严格校验（RT-12-03）", () => {
  it("合法稳定版响应通过并给出平台兼容信息", () => {
    const result = validateReleasePayload(payloadFor(), PLATFORM);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.release).toEqual({
      version: "0.2.0",
      tagName: "v0.2.0",
      releasePageUrl: `${OFFICIAL_RELEASE_PAGE}/tag/v0.2.0`,
      publishedAt: "2026-12-01T08:00:00Z",
      notes: "发布说明：修复若干问题\n- 手动检查更新",
      platformCompatible: true,
      assetName: "Auronex_0.2.0_aarch64.dmg",
      platformLabel: "macOS（aarch64）DMG",
    });
  });

  it("不带前导 v 的 tag 也接受，版本号与发布页精确对应", () => {
    const result = validateReleasePayload(payloadFor("0.2.0"), PLATFORM);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.release.version).toBe("0.2.0");
    expect(result.release.tagName).toBe("0.2.0");
    expect(result.release.releasePageUrl).toBe(`${OFFICIAL_RELEASE_PAGE}/tag/0.2.0`);
  });

  it("name/body/published_at 可缺省或为 null；assets 可为空", () => {
    const base = payloadFor();
    delete base.name;
    delete base.body;
    delete base.published_at;
    const result = validateReleasePayload({ ...base, assets: [] }, PLATFORM);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.release.notes).toBe("");
    expect(result.release.publishedAt).toBeNull();
    expect(result.release.platformCompatible).toBe(false);
    expect(result.release.assetName).toBeNull();

    const nulled = { ...payloadFor(), name: null, body: null, published_at: null };
    const nullResult = validateReleasePayload(nulled, PLATFORM);
    expect(nullResult.ok).toBe(true);
    if (nullResult.ok) {
      expect(nullResult.release.notes).toBe("");
      expect(nullResult.release.publishedAt).toBeNull();
    }
  });

  it("接受带时区偏移/小数秒的合法 ISO 时间戳", () => {
    for (const published of ["2026-12-01T08:00:00+08:00", "2026-12-01T08:00:00.123Z"]) {
      const result = validateReleasePayload(payloadFor(DEFAULT_TAG, { published_at: published }), PLATFORM);
      expect(result.ok).toBe(true);
      if (result.ok) expect(result.release.publishedAt).toBe(published);
    }
  });

  it("忽略 GitHub 的额外字段（author、id 等）", () => {
    const result = validateReleasePayload(
      payloadFor(DEFAULT_TAG, { id: 123, author: { login: "bot" }, assets: [] }),
      PLATFORM,
    );
    expect(result.ok).toBe(true);
  });

  it.each([null, undefined, "text", 42, true, [], [1, 2]])("非对象响应 %j → invalid_payload", (raw) => {
    const result = validateReleasePayload(raw, PLATFORM);
    expect(result).toMatchObject({ ok: false, detailCode: "invalid_payload", reason: "响应格式无效" });
  });

  const nonStableCases: Array<[string, Record<string, unknown>]> = [
    ["prerelease=true", { prerelease: true }],
    ["draft=true", { draft: true }],
    ["prerelease 缺失", { prerelease: undefined }],
    ["draft 缺失", { draft: undefined }],
    ["prerelease 为字符串", { prerelease: "false" }],
    ["draft 为 0", { draft: 0 }],
    ["prerelease 为 null", { prerelease: null }],
  ];
  it.each(nonStableCases)("非稳定版（%s）→ not_stable", (_label, override) => {
    const payload = payloadFor(DEFAULT_TAG, override);
    const result = validateReleasePayload(payload, PLATFORM);
    expect(result).toMatchObject({
      ok: false,
      detailCode: "not_stable",
      reason: "响应不是稳定版发布",
    });
  });

  it.each([
    ["预发布 tag", "v1.2.3-beta.1"],
    ["构建元数据 tag", "v1.2.3+build.5"],
    ["缺少 patch", "v1.2"],
    ["多余段", "1.2.3.4"],
    ["前导零", "v01.2.3"],
    ["负号", "v-1.2.3"],
    ["大写 V", "V1.2.3"],
    ["非数字", "v1.2.x"],
    ["空白", " v1.2.3"],
    ["空串", ""],
    ["超长 tag", `v1.2.3${"0".repeat(60)}`],
    ["非字符串 tag", 123],
    ["null tag", null],
  ])("非法 tag_name（%s）→ invalid_tag", (_label, tag) => {
    const payload = payloadFor(DEFAULT_TAG, { tag_name: tag });
    const result = validateReleasePayload(payload, PLATFORM);
    expect(result).toMatchObject({ ok: false, detailCode: "invalid_tag" });
  });

  it.each([
    ["其它仓库", "https://github.com/evil/auronex-remote-access-studio/releases/tag/v0.2.0"],
    ["前缀伪装主机", "https://github.com.evil.com/Wylnexus/auronex-remote-access-studio/releases/tag/v0.2.0"],
    ["http 而非 https", "http://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/v0.2.0"],
    ["带查询参数", `${OFFICIAL_RELEASE_PAGE}/tag/v0.2.0?x=1`],
    ["带片段", `${OFFICIAL_RELEASE_PAGE}/tag/v0.2.0#notes`],
    ["尾部斜杠", `${OFFICIAL_RELEASE_PAGE}/tag/v0.2.0/`],
    ["tag 不匹配", `${OFFICIAL_RELEASE_PAGE}/tag/v0.2.1`],
    ["非 tag 发布页", `${OFFICIAL_RELEASE_PAGE}`],
    ["缺省 html_url", undefined],
    ["非字符串 html_url", 123],
    ["用户信息", "https://user@github.com/Wylnexus/auronex-remote-access-studio/releases/tag/v0.2.0"],
  ])("非官方发布页（%s）→ release_url_not_official", (_label, htmlUrl) => {
    const payload = payloadFor(DEFAULT_TAG, { html_url: htmlUrl });
    const result = validateReleasePayload(payload, PLATFORM);
    expect(result).toMatchObject({
      ok: false,
      detailCode: "release_url_not_official",
      reason: "发布页地址不是官方地址",
    });
  });

  it("发布说明超过 16,000 字符 → notes_too_long；恰好 16,000 接受", () => {
    const tooLong = validateReleasePayload(
      payloadFor(DEFAULT_TAG, { body: "字".repeat(MAX_RELEASE_NOTES_CHARS + 1) }),
      PLATFORM,
    );
    expect(tooLong).toMatchObject({ ok: false, detailCode: "notes_too_long" });
    const exact = validateReleasePayload(
      payloadFor(DEFAULT_TAG, { body: "字".repeat(MAX_RELEASE_NOTES_CHARS) }),
      PLATFORM,
    );
    expect(exact.ok).toBe(true);
    if (exact.ok) expect(exact.release.notes.length).toBe(MAX_RELEASE_NOTES_CHARS);
  });

  it("body 类型错误 → invalid_payload", () => {
    for (const body of [123, {}, [], true]) {
      const result = validateReleasePayload(payloadFor(DEFAULT_TAG, { body }), PLATFORM);
      expect(result).toMatchObject({ ok: false, detailCode: "invalid_payload" });
    }
  });

  it("name 超长（>200）或类型错误 → invalid_payload；200 接受", () => {
    expect(
      validateReleasePayload(payloadFor(DEFAULT_TAG, { name: "n".repeat(201) }), PLATFORM),
    ).toMatchObject({ ok: false, detailCode: "invalid_payload" });
    expect(
      validateReleasePayload(payloadFor(DEFAULT_TAG, { name: 99 }), PLATFORM),
    ).toMatchObject({ ok: false, detailCode: "invalid_payload" });
    expect(
      validateReleasePayload(payloadFor(DEFAULT_TAG, { name: "n".repeat(200) }), PLATFORM).ok,
    ).toBe(true);
  });

  it.each([
    ["非日期字符串", "not-a-date"],
    ["过长", `2026-12-01T08:00:00Z${" ".repeat(21)}`],
    ["类型错误", 1730000000],
    ["空串", ""],
    ["缺少时区", "2026-12-01T08:00:00"],
    ["非法月份", "2026-13-01T08:00:00Z"],
  ])("published_at 非法（%s）→ invalid_payload", (_label, publishedAt) => {
    const result = validateReleasePayload(
      payloadFor(DEFAULT_TAG, { published_at: publishedAt }),
      PLATFORM,
    );
    expect(result).toMatchObject({ ok: false, detailCode: "invalid_payload" });
  });

  it("assets 非数组 → invalid_payload", () => {
    for (const assets of [undefined, null, "x", {}, 1]) {
      const result = validateReleasePayload(payloadFor(DEFAULT_TAG, { assets }), PLATFORM);
      expect(result).toMatchObject({ ok: false, detailCode: "invalid_payload" });
    }
  });

  it("assets 超过 100 项 → 拒绝；恰好 100 项接受", () => {
    const asset = {
      name: "Auronex_0.2.0_x64.msi",
      browser_download_url: `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}v0.2.0/Auronex_0.2.0_x64.msi`,
    };
    const over = validateReleasePayload(
      payloadFor(DEFAULT_TAG, { assets: Array.from({ length: 101 }, () => ({ ...asset })) }),
      PLATFORM,
    );
    expect(over).toMatchObject({ ok: false, detailCode: "too_many_assets" });
    const exact = validateReleasePayload(
      payloadFor(DEFAULT_TAG, { assets: Array.from({ length: 100 }, () => ({ ...asset })) }),
      PLATFORM,
    );
    expect(exact.ok).toBe(true);
  });

  it("资产 name 非法（缺失/空/超长/非字符串）→ invalid_payload", () => {
    const baseAsset = {
      name: "Auronex_0.2.0_aarch64.dmg",
      browser_download_url: `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}v0.2.0/Auronex_0.2.0_aarch64.dmg`,
    };
    const invalidAssets = [
      { browser_download_url: baseAsset.browser_download_url },
      { name: "", browser_download_url: baseAsset.browser_download_url },
      { name: "n".repeat(201), browser_download_url: baseAsset.browser_download_url },
      { name: 12, browser_download_url: baseAsset.browser_download_url },
      "not-an-object",
      null,
    ];
    for (const asset of invalidAssets) {
      const result = validateReleasePayload(payloadFor(DEFAULT_TAG, { assets: [asset] }), PLATFORM);
      expect(result).toMatchObject({ ok: false, detailCode: "invalid_payload" });
    }
  });

  it.each([
    ["其它仓库路径", "https://github.com/Wylnexus/auronex-remote-access-studio/releases/download-other/v0.2.0/x.dmg"],
    ["前缀伪装主机", "https://github.com.evil.com/Wylnexus/auronex-remote-access-studio/releases/download/v0.2.0/x.dmg"],
    ["其它仓库名", "https://github.com/Wylnexus/other/releases/download/v0.2.0/x.dmg"],
    ["http 而非 https", "http://github.com/Wylnexus/auronex-remote-access-studio/releases/download/v0.2.0/x.dmg"],
    ["仅前缀无文件名", OFFICIAL_RELEASE_DOWNLOAD_PREFIX],
    ["路径穿越", `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}../../evil/x.dmg`],
    ["含空白", `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}v0.2.0/a b.dmg`],
    ["含反斜杠", `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}v0.2.0/a\\b.dmg`],
    ["超长（>2048）", `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}${"a".repeat(2100)}`],
    ["缺省 URL", undefined],
    ["非字符串 URL", 123],
  ])("非官方资产 URL（%s）→ 整份拒绝 asset_url_not_official", (_label, url) => {
    const goodAsset = {
      name: "Auronex_0.2.0_aarch64.dmg",
      browser_download_url: `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}v0.2.0/Auronex_0.2.0_aarch64.dmg`,
    };
    const badAsset = { name: "Auronex_0.2.0_x64.dmg", browser_download_url: url };
    // 即使排在一个合法资产之后，坏资产也必须导致整份响应被拒绝。
    const result = validateReleasePayload(payloadFor(DEFAULT_TAG, { assets: [goodAsset, badAsset] }), PLATFORM);
    expect(result).toMatchObject({
      ok: false,
      detailCode: "asset_url_not_official",
      reason: "安装包地址不是官方地址",
    });
  });

  it("平台兼容性由已校验资产计算（Windows / Linux / 不兼容）", () => {
    const windowsAssets = [
      {
        name: "Auronex_0.2.0_x64_en-US.msi",
        browser_download_url: `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}v0.2.0/Auronex_0.2.0_x64_en-US.msi`,
      },
    ];
    const win = validateReleasePayload(payloadFor(DEFAULT_TAG, { assets: windowsAssets }), {
      os: "windows",
      arch: "x86_64",
    });
    expect(win.ok).toBe(true);
    if (win.ok) {
      expect(win.release.platformCompatible).toBe(true);
      expect(win.release.assetName).toBe("Auronex_0.2.0_x64_en-US.msi");
      expect(win.release.platformLabel).toBe("Windows（x86_64）MSI");
    }
    // 同一响应在 macOS 上不兼容，但仍允许展示发布信息（不自动下载）。
    const mac = validateReleasePayload(payloadFor(DEFAULT_TAG, { assets: windowsAssets }), PLATFORM);
    expect(mac.ok).toBe(true);
    if (mac.ok) {
      expect(mac.release.platformCompatible).toBe(false);
      expect(mac.release.assetName).toBeNull();
      expect(mac.release.platformLabel).toBe("macOS（aarch64）DMG");
    }
  });
});

// ---------------------------------------------------------------- 平台资产矩阵

describe("resolvePlatformAsset 平台资产解析矩阵（RT-12-07）", () => {
  const asset = (name: string) => ({ name });
  const names = (...items: string[]) => items.map(asset);

  it("macOS aarch64 匹配 .dmg 中的 aarch64/arm64", () => {
    expect(resolvePlatformAsset("macos", "aarch64", names("Auronex_0.2.0_aarch64.dmg"))).toEqual({
      compatible: true,
      assetName: "Auronex_0.2.0_aarch64.dmg",
      platformLabel: "macOS（aarch64）DMG",
    });
    expect(resolvePlatformAsset("darwin", "arm64", names("Auronex_0.2.0_arm64.dmg"))).toMatchObject({
      compatible: true,
      assetName: "Auronex_0.2.0_arm64.dmg",
    });
    expect(resolvePlatformAsset("macOS", "aarch64", names("Auronex_0.2.0_x64.dmg"))).toEqual({
      compatible: false,
      assetName: null,
      platformLabel: "macOS（aarch64）DMG",
    });
  });

  it("macOS x86_64 匹配 x64/x86_64/amd64 的 .dmg", () => {
    for (const name of [
      "Auronex_0.2.0_x64.dmg",
      "Auronex_0.2.0_x86_64.dmg",
      "Auronex_0.2.0_amd64.dmg",
    ]) {
      expect(resolvePlatformAsset("macos", "x86_64", names(name))).toEqual({
        compatible: true,
        assetName: name,
        platformLabel: "macOS（x86_64）DMG",
      });
    }
    expect(
      resolvePlatformAsset("macos", "x86_64", names("Auronex_0.2.0_aarch64.dmg")),
    ).toMatchObject({ compatible: false, assetName: null });
    expect(resolvePlatformAsset("macos", "x86_64", names("Auronex_0.2.0_x64.pkg"))).toMatchObject({
      compatible: false,
      assetName: null,
    });
  });

  it("Windows x86_64 匹配 x64/amd64/x86_64 或无架构标记的 .msi", () => {
    for (const name of [
      "Auronex_0.2.0_x64_en-US.msi",
      "Auronex_0.2.0_amd64.msi",
      "Auronex_0.2.0_x86_64.msi",
      "Auronex_0.2.0.msi",
      "Auronex-setup-windows.msi",
    ]) {
      expect(resolvePlatformAsset("windows", "x86_64", names(name))).toEqual({
        compatible: true,
        assetName: name,
        platformLabel: "Windows（x86_64）MSI",
      });
    }
  });

  it("Windows 不匹配 arm64/aarch64/32 位标记，也不接受非 .msi", () => {
    for (const name of [
      "Auronex_0.2.0_arm64.msi",
      "Auronex_0.2.0_aarch64.msi",
      "Auronex_0.2.0_x86.msi",
      "Auronex_0.2.0_x64.exe",
      "Auronex_0.2.0_x64.dmg",
      "Auronex_0.2.0_x64.msi.sig",
    ]) {
      expect(resolvePlatformAsset("windows", "x86_64", names(name))).toEqual({
        compatible: false,
        assetName: null,
        platformLabel: "Windows（x86_64）MSI",
      });
    }
    // Windows aarch64 不在首发目标内 → 始终不兼容。
    expect(
      resolvePlatformAsset("windows", "aarch64", names("Auronex_0.2.0_arm64.msi")),
    ).toMatchObject({ compatible: false, assetName: null });
  });

  it("Linux x86_64 匹配 .deb/.rpm 且含 x86_64/amd64", () => {
    expect(resolvePlatformAsset("linux", "x86_64", names("auronex_0.2.0_amd64.deb"))).toEqual({
      compatible: true,
      assetName: "auronex_0.2.0_amd64.deb",
      platformLabel: "Linux（x86_64）DEB",
    });
    expect(resolvePlatformAsset("linux", "amd64", names("auronex-0.2.0.x86_64.rpm"))).toEqual({
      compatible: true,
      assetName: "auronex-0.2.0.x86_64.rpm",
      platformLabel: "Linux（x86_64）RPM",
    });
    expect(resolvePlatformAsset("linux", "x86_64", names("auronex_0.2.0_x86_64.deb"))).toMatchObject({
      compatible: true,
      platformLabel: "Linux（x86_64）DEB",
    });
  });

  it("Linux 不匹配非 x86_64 资产、无架构标记或非 deb/rpm", () => {
    for (const name of [
      "auronex_0.2.0_aarch64.deb",
      "auronex_0.2.0_arm64.rpm",
      "auronex_0.2.0_x64.deb",
      "auronex_0.2.0.deb",
      "auronex_0.2.0_amd64.AppImage",
      "auronex_0.2.0_amd64.dmg",
    ]) {
      expect(resolvePlatformAsset("linux", "x86_64", names(name))).toEqual({
        compatible: false,
        assetName: null,
        platformLabel: "Linux（x86_64）DEB/RPM",
      });
    }
    // Linux aarch64 不在首发目标内 → 不兼容。
    expect(
      resolvePlatformAsset("linux", "aarch64", names("auronex_0.2.0_aarch64.deb")),
    ).toEqual({
      compatible: false,
      assetName: null,
      platformLabel: "Linux（aarch64）DEB/RPM",
    });
  });

  it("按资产顺序选择第一个匹配项", () => {
    expect(
      resolvePlatformAsset(
        "macos",
        "x86_64",
        names("Auronex_0.2.0_aarch64.dmg", "Auronex_0.2.0_x64.dmg", "Auronex_0.2.0_amd64.dmg"),
      ),
    ).toMatchObject({ compatible: true, assetName: "Auronex_0.2.0_x64.dmg" });
    expect(
      resolvePlatformAsset(
        "macos",
        "aarch64",
        names("Auronex_0.2.0_x64.dmg", "Auronex_0.2.0_aarch64.dmg"),
      ),
    ).toMatchObject({ compatible: true, assetName: "Auronex_0.2.0_aarch64.dmg" });
  });

  it("未知 os / arch 一律不兼容，并给出可展示标签", () => {
    expect(resolvePlatformAsset("other", "aarch64", names("Auronex_0.2.0_aarch64.dmg"))).toEqual({
      compatible: false,
      assetName: null,
      platformLabel: "未知平台（aarch64）",
    });
    expect(resolvePlatformAsset("freebsd", "x86_64", [])).toEqual({
      compatible: false,
      assetName: null,
      platformLabel: "未知平台（x86_64）",
    });
    expect(resolvePlatformAsset("macos", "other", names("Auronex_0.2.0_aarch64.dmg"))).toEqual({
      compatible: false,
      assetName: null,
      platformLabel: "macOS（未知）DMG",
    });
    expect(resolvePlatformAsset("macos", "", names("Auronex_0.2.0_aarch64.dmg"))).toEqual({
      compatible: false,
      assetName: null,
      platformLabel: "macOS（未知）DMG",
    });
    expect(resolvePlatformAsset("linux", "armv7", names("auronex_0.2.0_armv7.deb"))).toEqual({
      compatible: false,
      assetName: null,
      platformLabel: "Linux（armv7）DEB/RPM",
    });
  });

  it("空资产列表/缺省 name 的资产不抛错，视为不兼容", () => {
    expect(resolvePlatformAsset("macos", "aarch64", [])).toMatchObject({ compatible: false });
    expect(
      resolvePlatformAsset("macos", "aarch64", [{}, { name: 42 }, { name: "" }] as unknown as { name?: unknown }[]),
    ).toMatchObject({ compatible: false, assetName: null });
  });
});

// ---------------------------------------------------------------- checkForUpdate 行为

describe("checkForUpdate 成功路径（RT-12-01/03/05/07/08）", () => {
  it("新版本 → update-available；只请求一次且 options 含 redirect:error / cache:no-store / Accept", async () => {
    const { fetchMock, fetchImpl } = makeFetch(async () => jsonResponse(payloadFor()));
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl,
    });

    expect(result.kind).toBe("update-available");
    if (result.kind !== "update-available") return;
    expect(result.currentVersion).toBe("0.1.0");
    expect(result.release.version).toBe("0.2.0");
    expect(result.release.tagName).toBe("v0.2.0");
    expect(result.release.releasePageUrl).toBe(`${OFFICIAL_RELEASE_PAGE}/tag/v0.2.0`);
    expect(result.release.platformCompatible).toBe(true);
    expect(result.release.assetName).toBe("Auronex_0.2.0_aarch64.dmg");

    // 不自动下载/安装：只有一次 GET 官方 API 的请求，没有任何资产/发布页请求。
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0]!;
    expect(url).toBe(OFFICIAL_RELEASE_API_URL);
    expect(init?.method).toBe("GET");
    expect(init?.redirect).toBe("error");
    expect(init?.cache).toBe("no-store");
    expect(init?.headers).toEqual({ Accept: "application/vnd.github+json" });
    expect(init?.signal).toBeInstanceOf(AbortSignal);
    expect(init?.body).toBeUndefined();
  });

  it("相同版本 → up-to-date，仍返回发布信息", async () => {
    const { fetchImpl } = makeFetch(async () => jsonResponse(payloadFor()));
    const result = await checkForUpdate({
      currentVersion: "0.2.0",
      platform: PLATFORM,
      fetchImpl,
    });
    const release = expectAvailable(result, "up-to-date");
    expect(release.version).toBe("0.2.0");
    if (result.kind === "up-to-date") expect(result.currentVersion).toBe("0.2.0");
  });

  it("官方最新版比当前版本旧 → up-to-date（不降级）", async () => {
    const { fetchImpl } = makeFetch(async () => jsonResponse(payloadFor("v0.1.9")));
    const result = await checkForUpdate({
      currentVersion: "0.2.0",
      platform: PLATFORM,
      fetchImpl,
    });
    const release = expectAvailable(result, "up-to-date");
    expect(release.version).toBe("0.1.9");
  });

  it("当前平台无匹配安装包 → 仍返回 release + platformCompatible=false，不下载任何资产", async () => {
    const { fetchMock, fetchImpl } = makeFetch(async () =>
      jsonResponse(
        payloadFor(DEFAULT_TAG, {
          assets: [
            {
              name: "Auronex_0.2.0_x64.dmg",
              browser_download_url: `${OFFICIAL_RELEASE_DOWNLOAD_PREFIX}v0.2.0/Auronex_0.2.0_x64.dmg`,
            },
          ],
        }),
      ),
    );
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl,
    });
    const release = expectAvailable(result, "update-available");
    expect(release.platformCompatible).toBe(false);
    expect(release.assetName).toBeNull();
    expect(release.platformLabel).toBe("macOS（aarch64）DMG");
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0]![0]).toBe(OFFICIAL_RELEASE_API_URL);
  });

  it("每次调用都真实 fetch、不读缓存：两次调用得到各自的新响应", async () => {
    const responses = [
      jsonResponse(payloadFor("v0.2.0", { body: "第一次响应" })),
      jsonResponse(payloadFor("v0.3.0", { body: "第二次响应" })),
    ];
    const fetchMock = vi.fn(async () => responses.shift()!);
    const fetchImpl = fetchMock as unknown as typeof fetch;

    const first = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expect(first.kind).toBe("update-available");
    if (first.kind === "update-available") {
      expect(first.release.version).toBe("0.2.0");
      expect(first.release.notes).toBe("第一次响应");
    }

    const second = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expect(second.kind).toBe("update-available");
    if (second.kind === "update-available") {
      expect(second.release.version).toBe("0.3.0");
      expect(second.release.notes).toBe("第二次响应");
    }
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it("成功后清理超时定时器（fake timers 下无残留）", async () => {
    vi.useFakeTimers();
    const { fetchImpl } = makeFetch(async () => jsonResponse(payloadFor()));
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl,
      timeoutMs: 1_000,
    });
    expect(result.kind).toBe("update-available");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("不传 timeoutMs 时使用默认 8s，且默认 fetchImpl 存在性检查不影响显式注入", async () => {
    const { fetchMock, fetchImpl } = makeFetch(async () => jsonResponse(payloadFor()));
    await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expect(fetchMock).toHaveBeenCalledTimes(1);
    // 传 timeoutMs 为非法值（0/负数/NaN）时回退默认值，不立即失败。
    const second = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl,
      timeoutMs: 0,
    });
    expect(second.kind).toBe("update-available");
  });
});

describe("checkForUpdate 输入与 HTTP 失败分支（RT-12-06）", () => {
  it.each([
    ["带 v 前缀", "v0.1.0"],
    ["缺少 patch", "0.1"],
    ["空串", ""],
    ["预发布", "0.1.0-beta.1"],
    ["非字符串", 123 as unknown as string],
  ])("当前版本非法（%s）→ invalid_current_version，且不发起请求", async (_label, currentVersion) => {
    const { fetchMock, fetchImpl } = makeFetch(async () => jsonResponse(payloadFor()));
    const result = await checkForUpdate({ currentVersion, platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "invalid_current_version", "当前版本信息无效");
    if (result.kind === "unavailable") expect(result.currentVersion).toBe(
      typeof currentVersion === "string" ? currentVersion : "",
    );
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("404 → not_found（官方尚未发布稳定版本）", async () => {
    const { fetchMock, fetchImpl } = makeFetch(async () => new Response(null, { status: 404 }));
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "not_found", "官方尚未发布稳定版本");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it.each([403, 429])("%i → rate_limited", async (status) => {
    const { fetchMock, fetchImpl } = makeFetch(
      async () => new Response("rate limited", { status }),
    );
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "rate_limited", "更新服务暂时不可用，请稍后再试");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it.each([500, 502, 503, 201, 204, 400, 401, 410])("%i → http_status", async (status) => {
    const { fetchMock, fetchImpl } = makeFetch(
      async () => new Response(null, { status }),
    );
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "http_status", "更新服务返回异常状态");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("500 后不自动重试：即使后续响应合法也只调用一次 fetch", async () => {
    const fetchMock = vi
      .fn<FetchHandler>()
      .mockResolvedValueOnce(new Response(null, { status: 500 }))
      .mockResolvedValueOnce(jsonResponse(payloadFor()));
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
    });
    expectUnavailable(result, "http_status");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("网络错误 → network，且不重试", async () => {
    const fetchMock = vi
      .fn<FetchHandler>()
      .mockRejectedValueOnce(new TypeError("fetch failed"))
      .mockResolvedValueOnce(jsonResponse(payloadFor()));
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
    });
    expectUnavailable(result, "network", "无法连接官方更新服务");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("fetch 返回非对象（运行时防御）→ network", async () => {
    const { fetchImpl } = makeFetch(async () => null as unknown as Response);
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "network", "无法连接官方更新服务");
  });
});

// ---------------------------------------------------------------- 重定向

describe("checkForUpdate 重定向拒绝（RT-12-04，比仅同 origin 更严格）", () => {
  it("fetch 因 redirect:error 拒绝（含 redirect 语义）→ redirect_rejected", async () => {
    const fetchMock = vi.fn(async () => {
      throw new TypeError("Failed to fetch: redirect mode is set to error");
    });
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
    });
    expectUnavailable(result, "redirect_rejected");
    if (result.kind === "unavailable") expect(result.reason).toContain("重定向");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("响应被标记 redirected → redirect_rejected（即使状态 200）", async () => {
    const redirected = {
      status: 200,
      redirected: true,
      url: OFFICIAL_RELEASE_API_URL,
      type: "basic",
      body: null,
      text: async () => JSON.stringify(payloadFor()),
    } as unknown as Response;
    const { fetchImpl } = makeFetch(async () => redirected);
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "redirect_rejected");
  });

  it("最终 URL 不是官方 API（非空且不同）→ redirect_rejected", async () => {
    const moved = {
      status: 200,
      redirected: false,
      url: "https://evil.example/releases/latest",
      type: "basic",
      body: null,
      text: async () => JSON.stringify(payloadFor()),
    } as unknown as Response;
    const { fetchImpl } = makeFetch(async () => moved);
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "redirect_rejected");
  });

  it("opaqueredirect 响应 → redirect_rejected", async () => {
    const opaque = {
      status: 0,
      redirected: false,
      url: "",
      type: "opaqueredirect",
      body: null,
      text: async () => "",
    } as unknown as Response;
    const { fetchImpl } = makeFetch(async () => opaque);
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "redirect_rejected");
  });

  it.each([301, 302, 303, 307, 308])("3xx 状态码 %i → redirect_rejected（防御性拒绝）", async (status) => {
    const location = { status, headers: { location: "https://evil.example/" }, body: null, text: async () => "" };
    const { fetchImpl } = makeFetch(async () => location as unknown as Response);
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "redirect_rejected");
  });

  it("Response.redirect 构造的 302 → redirect_rejected", async () => {
    const { fetchImpl } = makeFetch(async () => Response.redirect("https://evil.example/", 302));
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "redirect_rejected");
  });

  it("响应 URL 显式等于官方 API 时正常通过", async () => {
    const same = {
      status: 200,
      redirected: false,
      url: OFFICIAL_RELEASE_API_URL,
      type: "basic",
      body: null,
      text: async () => JSON.stringify(payloadFor()),
    } as unknown as Response;
    const { fetchImpl } = makeFetch(async () => same);
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expect(result.kind).toBe("update-available");
  });
});

// ---------------------------------------------------------------- 响应大小与格式

describe("checkForUpdate 响应大小限制（RT-12-05，256 KiB 流式上限）", () => {
  it("流式多块累计超过 256 KiB → 立即 cancel 并返回 response_too_large", async () => {
    let cancelled = false;
    const stream = infiniteStream(64 * 1024, () => {
      cancelled = true;
    });
    const { fetchMock, fetchImpl } = makeFetch(async () => new Response(stream, { status: 200 }));
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "response_too_large", "响应过大，已拒绝");
    expect(cancelled).toBe(true);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("分块流恰好 256 KiB 的合法响应被接受；多 1 字节即拒绝", async () => {
    const exactText = asciiPayloadOfSize(MAX_RELEASE_RESPONSE_BYTES);
    const exactBytes = new TextEncoder().encode(exactText);
    expect(exactBytes.byteLength).toBe(MAX_RELEASE_RESPONSE_BYTES);
    let exactCancelled = false;
    let exactOffset = 0;
    const exactStream = new ReadableStream<Uint8Array>({
      pull(controller) {
        if (exactOffset >= exactBytes.byteLength) {
          controller.close();
          return;
        }
        const end = Math.min(exactOffset + 16 * 1024, exactBytes.byteLength);
        controller.enqueue(exactBytes.slice(exactOffset, end));
        exactOffset = end;
        if (exactOffset >= exactBytes.byteLength) controller.close();
      },
      cancel() {
        exactCancelled = true;
      },
    });
    const ok = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: (async () => new Response(exactStream, { status: 200 })) as unknown as typeof fetch,
    });
    expect(ok.kind).toBe("update-available");
    expect(exactCancelled).toBe(false);

    const overText = asciiPayloadOfSize(MAX_RELEASE_RESPONSE_BYTES + 1);
    const over = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: (async () => new Response(overText, { status: 200 })) as unknown as typeof fetch,
    });
    expectUnavailable(over, "response_too_large");
  });

  it("无 body 时退回 text() 并校验 UTF-8 字节长度", async () => {
    const okResponse = {
      status: 200,
      redirected: false,
      url: "",
      type: "basic",
      body: null,
      text: async () => JSON.stringify(payloadFor()),
    } as unknown as Response;
    const ok = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: (async () => okResponse) as unknown as typeof fetch,
    });
    expect(ok.kind).toBe("update-available");

    // 中文每字 3 字节：字符数小于 256 KiB 但字节数超限也必须拒绝。
    const hugeText = {
      status: 200,
      redirected: false,
      url: "",
      type: "basic",
      body: null,
      text: async () => "字".repeat(Math.ceil(MAX_RELEASE_RESPONSE_BYTES / 3) + 10),
    } as unknown as Response;
    const tooLarge = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: (async () => hugeText) as unknown as typeof fetch,
    });
    expectUnavailable(tooLarge, "response_too_large");
  });

  it("既无 body 也无 text() 的异常响应 → invalid_json", async () => {
    const broken = {
      status: 200,
      redirected: false,
      url: "",
      type: "basic",
      body: null,
    } as unknown as Response;
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: (async () => broken) as unknown as typeof fetch,
    });
    expectUnavailable(result, "invalid_json", "响应格式无效");
  });
});

describe("checkForUpdate 畸形/不完整响应（RT-12-03/05）", () => {
  it("非 JSON 响应 → invalid_json", async () => {
    const { fetchImpl } = makeFetch(async () => new Response("not-json", { status: 200 }));
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "invalid_json", "响应格式无效");
  });

  it("空响应体 → invalid_json", async () => {
    const { fetchImpl } = makeFetch(async () => new Response("", { status: 200 }));
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "invalid_json", "响应格式无效");
  });

  it("截断的 JSON → invalid_json", async () => {
    const { fetchImpl } = makeFetch(
      async () => new Response('{"tag_name":"v0.2.0","assets":[]', { status: 200 }),
    );
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "invalid_json", "响应格式无效");
  });

  it("流中途错误（不完整响应）→ invalid_json", async () => {
    const encoder = new TextEncoder();
    let pulled = 0;
    const stream = new ReadableStream<Uint8Array>({
      pull(controller) {
        if (pulled === 0) {
          pulled = 1;
          controller.enqueue(encoder.encode('{"tag_name":"v0.2.0"'));
        } else {
          controller.error(new Error("connection reset"));
        }
      },
    });
    const { fetchImpl } = makeFetch(async () => new Response(stream, { status: 200 }));
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "invalid_json", "响应格式无效");
  });

  it("非法 UTF-8 字节 → invalid_json", async () => {
    const { fetchImpl } = makeFetch(
      async () => new Response(new Uint8Array([0x7b, 0xff, 0xfe, 0x7d]), { status: 200 }),
    );
    const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
    expectUnavailable(result, "invalid_json", "响应格式无效");
  });

  it("schema 校验失败按 detailCode 归并（not_stable / release_url_not_official / asset_url_not_official / notes_too_long）", async () => {
    const cases: Array<[Record<string, unknown>, string]> = [
      [{ prerelease: true }, "not_stable"],
      [{ html_url: "https://evil.example/releases/tag/v0.2.0" }, "release_url_not_official"],
      [
        {
          assets: [
            {
              name: "Auronex_0.2.0_aarch64.dmg",
              browser_download_url: "https://evil.example/Auronex_0.2.0_aarch64.dmg",
            },
          ],
        },
        "asset_url_not_official",
      ],
      [{ body: "x".repeat(MAX_RELEASE_NOTES_CHARS + 1) }, "notes_too_long"],
      [{ assets: "not-an-array" }, "invalid_payload"],
      [{ tag_name: "v0.2.0-rc.1" }, "invalid_tag"],
    ];
    for (const [override, code] of cases) {
      const { fetchImpl } = makeFetch(async () => jsonResponse(payloadFor(DEFAULT_TAG, override)));
      const result = await checkForUpdate({ currentVersion: "0.1.0", platform: PLATFORM, fetchImpl });
      expectUnavailable(result, code);
      if (result.kind === "unavailable") expect(result.currentVersion).toBe("0.1.0");
    }
  });

  it("schema 校验失败不自动重试", async () => {
    const fetchMock = vi
      .fn<FetchHandler>()
      .mockResolvedValueOnce(jsonResponse(payloadFor(DEFAULT_TAG, { draft: true })))
      .mockResolvedValueOnce(jsonResponse(payloadFor()));
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
    });
    expectUnavailable(result, "not_stable");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});

// ---------------------------------------------------------------- 超时

describe("checkForUpdate 超时与定时器清理（RT-12-05/06）", () => {
  it("fetch 挂起且响应 abort → timeout（短超时 20ms，signal 被 abort）", async () => {
    let capturedSignal: AbortSignal | undefined;
    const fetchMock = vi.fn(
      (_input: RequestInfo | URL, init?: RequestInit): Promise<Response> =>
        new Promise<Response>((_resolve, reject) => {
          capturedSignal = init?.signal ?? undefined;
          init?.signal?.addEventListener("abort", () => {
            reject(new DOMException("The operation was aborted.", "AbortError"));
          });
        }),
    );
    const startedAt = Date.now();
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
      timeoutMs: 20,
    });
    expectUnavailable(result, "timeout", "检查更新超时");
    expect(capturedSignal?.aborted).toBe(true);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(Date.now() - startedAt).toBeLessThan(2_000);
  });

  it("fetch 完全忽略 abort 且永不返回 → 仍按 timeout 返回（不悬挂）", async () => {
    let capturedSignal: AbortSignal | undefined;
    const fetchMock = vi.fn(
      (_input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
        capturedSignal = init?.signal ?? undefined;
        return new Promise<Response>(() => {
          /* 永不 settle */
        });
      },
    );
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
      timeoutMs: 20,
    });
    expectUnavailable(result, "timeout", "检查更新超时");
    expect(capturedSignal?.aborted).toBe(true);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("响应体读取挂起（流永不产出）→ timeout", async () => {
    const stream = new ReadableStream<Uint8Array>({
      pull() {
        return new Promise<void>(() => {
          /* 永不产出 */
        });
      },
    });
    const fetchMock = vi.fn(async () => new Response(stream, { status: 200 }));
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
      timeoutMs: 20,
    });
    expectUnavailable(result, "timeout", "检查更新超时");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("超时后清理定时器（fake timers 下无残留），且不重试", async () => {
    vi.useFakeTimers();
    const fetchMock = vi.fn(
      (_input: RequestInfo | URL, _init?: RequestInit): Promise<Response> =>
        new Promise<Response>(() => {
          /* 永不 settle */
        }),
    );
    const promise = checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
      timeoutMs: 20,
    });
    await vi.advanceTimersByTimeAsync(20);
    const result = await promise;
    expectUnavailable(result, "timeout", "检查更新超时");
    expect(vi.getTimerCount()).toBe(0);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("timeoutMs 有效值时按该值超时，不等待默认 8s", async () => {
    const fetchMock = vi.fn(
      (_input: RequestInfo | URL, _init?: RequestInit): Promise<Response> =>
        new Promise<Response>(() => {}),
    );
    const startedAt = Date.now();
    const result = await checkForUpdate({
      currentVersion: "0.1.0",
      platform: PLATFORM,
      fetchImpl: fetchMock as unknown as typeof fetch,
      timeoutMs: 20,
    });
    expectUnavailable(result, "timeout");
    expect(Date.now() - startedAt).toBeLessThan(2_000);
  });
});
