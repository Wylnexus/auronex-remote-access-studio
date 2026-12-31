import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("C36：文档/配置与当前实现一致性（防漂移）", () => {
  it("capabilities 描述中的命令数量与实际 allow-* 数量一致", () => {
    const capability = JSON.parse(read("src-tauri/capabilities/minimal.json")) as {
      description: string;
      permissions: string[];
    };
    const allowCount = capability.permissions.filter((p) => p.startsWith("allow-")).length;
    expect(allowCount).toBe(49);
    expect(capability.description).toContain(`${allowCount} app commands`);
  });

  it("Cargo.toml 不再声明已移除的系统钥匙串依赖", () => {
    const cargo = read("src-tauri/Cargo.toml");
    expect(cargo).not.toMatch(/Keychain|Secret Service|keyring/i);
  });

  it("README 不再描述已移除的 46px/52px 窄栏，也不声称仓库无根 LICENSE", () => {
    const readme = read("README.md");
    expect(readme).not.toContain("46px");
    expect(readme).not.toContain("52px");
    expect(readme).not.toContain("仓库无根 `LICENSE`");
    expect(readme).toContain("Auronex Proprietary License");
  });

  it("核心 API 文档不再列出已移除的凭据适配器，并说明当前核心位置", () => {
    const api = read("docs/CORE_API_V1.md");
    expect(api).not.toContain("credential_store");
    expect(api).not.toContain("KeychainCredentialStore");
    expect(api).toContain("src-tauri/auronex-core");
  });

  it("候选发布记录明确标注仍对应 C4 且当前 HEAD 尚无对应候选", () => {
    const candidate = read("docs/RELEASE_CANDIDATE_0.1.0.md");
    expect(candidate).toContain("66b77d1");
    expect(candidate).toContain("当前状态（C36）");
    expect(candidate).toContain("尚无与当前 HEAD 对应的 CI 候选产物");
  });
});
