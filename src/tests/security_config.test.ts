import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");

// 阶段 9：CSP 仅新增一个用于“手动检查更新”的远端 origin（https://api.github.com）。
// 其余指令保持阶段 1 的严格基线；任何 `*`、`http:`、额外远端域都视为回归。
const EXPECTED_CSP =
  "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self' https://api.github.com; object-src 'none'; base-uri 'self'; frame-src 'none'";

const EXPECTED_APP_COMMANDS = [
  "app_info",
  "startup_status",
  "inspect_logs",
  "clear_logs",
  "recovery_inspect_db",
  "recovery_retry",
  "backup_list",
  "backup_create",
  "backup_restore",
  "data_retention_preview",
  "delete_local_data",
  "open_external_url",
  "third_party_notices",
];

function parseCsp(csp: string): Map<string, string[]> {
  const directives = new Map<string, string[]>();
  for (const part of csp.split(";")) {
    const tokens = part.trim().split(/\s+/).filter(Boolean);
    if (tokens.length === 0) continue;
    directives.set(tokens[0], tokens.slice(1));
  }
  return directives;
}

function readIndexCsp(): string {
  const html = readFileSync(resolve(root, "index.html"), "utf8");
  const matches = [...html.matchAll(/Content-Security-Policy"\s+content="([^"]+)"/g)];
  expect(matches).toHaveLength(1);
  return matches[0]![1];
}

function readTauriConfig(): {
  app: { security: { csp: string; capabilities: string[] } };
  bundle: { targets: string[] };
  build: { frontendDist: string };
  productName: string;
  identifier: string;
} {
  return JSON.parse(readFileSync(resolve(root, "src-tauri/tauri.conf.json"), "utf8"));
}

function readTauriCsp(): string {
  return readTauriConfig().app.security.csp;
}

function listSourceFiles(dir: string, acc: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    const full = resolve(dir, entry);
    if (statSync(full).isDirectory()) {
      listSourceFiles(full, acc);
    } else if (full.endsWith(".ts") && !full.includes(".test.ts")) {
      acc.push(full);
    }
  }
  return acc;
}

function relativeToRoot(full: string): string {
  return full.slice(root.length + 1);
}

describe("CSP：仅允许手动更新检查访问官方 API（RT-12-01/05/08/09）", () => {
  it("index.html 与 tauri.conf.json 使用完全一致的严格 CSP，且 connect-src 仅新增 https://api.github.com", () => {
    const htmlCsp = readIndexCsp();
    const tauriCsp = readTauriCsp();

    expect(htmlCsp).toBe(EXPECTED_CSP);
    expect(tauriCsp).toBe(EXPECTED_CSP);
    expect(htmlCsp).toBe(tauriCsp);

    const directives = parseCsp(htmlCsp);
    expect([...directives.keys()]).toEqual([
      "default-src",
      "script-src",
      "style-src",
      "img-src",
      "font-src",
      "connect-src",
      "object-src",
      "base-uri",
      "frame-src",
    ]);

    // connect-src 恰好是 'self' + 单一官方远端 origin。
    expect(directives.get("connect-src")).toEqual(["'self'", "https://api.github.com"]);

    // 整个 CSP 只有这一个远端 origin（无其它 https、无 http、无通配符）。
    expect(htmlCsp.match(/https:\/\//g)).toHaveLength(1);
    expect(htmlCsp).not.toMatch(/https?:\/\/(?!api\.github\.com\b)/);
    expect(htmlCsp).not.toMatch(/http:/i);
    expect(htmlCsp).not.toContain("*");
    expect(htmlCsp).not.toMatch(/(^|[\s;])https:(\s|;|$)/);
  });

  it("script-src / default-src 仍无任何远端来源；object-src、frame-src、base-uri 保持收紧", () => {
    const directives = parseCsp(readIndexCsp());
    expect(directives.get("default-src")).toEqual(["'self'"]);
    expect(directives.get("script-src")).toEqual(["'self'"]);
    expect(directives.get("object-src")).toEqual(["'none'"]);
    expect(directives.get("frame-src")).toEqual(["'none'"]);
    expect(directives.get("base-uri")).toEqual(["'self'"]);
    expect(directives.get("font-src")).toEqual(["'self'"]);
    expect(directives.get("style-src")).toEqual(["'self'", "'unsafe-inline'"]);
    expect(directives.get("img-src")).toEqual(["'self'", "data:"]);

    // 除 connect-src 外，没有任何指令包含 https 或远端主机。
    for (const [name, sources] of directives) {
      if (name === "connect-src") continue;
      for (const source of sources) {
        expect(source, `${name} must not allow remote ${source}`).not.toMatch(/https?:/);
        expect(source, `${name} must not allow wildcard host`).not.toContain("*");
      }
    }
  });

  it("tauri.conf.json 除 CSP/connect-src 外的关键字段未被改动", () => {
    const config = readTauriConfig();
    expect(config.productName).toBe("Auronex Remote Access Studio");
    expect(config.identifier).toBe("studio.auronex.remote-access");
    expect(config.build.frontendDist).toBe("../dist");
    expect(config.app.security.capabilities).toEqual(["minimal"]);
    expect(config.bundle.targets).toEqual(["dmg", "msi", "deb", "rpm"]);
  });
});

describe("Tauri 能力与 IPC 最小化（RT-12-08/09，阶段 1 基线保持）", () => {
  it("keeps the Tauri capability free of shell, fs, http and opener permissions", () => {
    const cap = JSON.parse(
      readFileSync(resolve(root, "src-tauri/capabilities/minimal.json"), "utf8"),
    ) as { permissions: string[] };
    // 只允许 core:event:default（ssh/sftp 事件监听）与应用命令 allowlist。
    expect(cap.permissions.filter((p) => !p.startsWith("allow-"))).toEqual([
      "core:event:default",
    ]);
    for (const forbidden of [
      "shell:",
      "fs:",
      "http:",
      "opener:",
      "dialog:",
      "updater:",
      "process:",
    ]) {
      expect(cap.permissions.some((permission) => permission.includes(forbidden))).toBe(false);
    }
  });

  it("allows every registered app command in build.rs/capability ACL (真实 IPC 可用性回归)", () => {
    // 根因回归：Tauri v2 在 AppManifest 声明命令后，未列入 AppManifest 或未在
    // capability 授予 allow-<kebab> 的命令会在运行时被 ACL 拒绝
    // （"not allowed. Command not found"），导致 startup_status 等全部 IPC 失败、
    // 真实应用启动即显示“核心启动失败”。此测试锁定三处清单一致。
    const libSource = readFileSync(resolve(root, "src-tauri/src/lib.rs"), "utf8");
    const buildSource = readFileSync(resolve(root, "src-tauri/build.rs"), "utf8");
    const cap = JSON.parse(
      readFileSync(resolve(root, "src-tauri/capabilities/minimal.json"), "utf8"),
    ) as { permissions: string[] };

    const handlerMarker = "generate_handler![";
    const handlerStart = libSource.indexOf(handlerMarker) + handlerMarker.length;
    const handlerBlock = libSource.slice(handlerStart, libSource.indexOf("]", handlerStart));
    const commands = handlerBlock
      .split(",")
      .map((item) => item.trim())
      .filter(Boolean);
    expect(commands).toHaveLength(42);

    const manifestMarker = "commands(&[";
    const manifestStart = buildSource.indexOf(manifestMarker) + manifestMarker.length;
    const manifestBlock = buildSource.slice(
      manifestStart,
      buildSource.indexOf("])", manifestStart),
    );
    const manifestCommands = [...manifestBlock.matchAll(/"([^"]+)"/g)].map((m) => m[1]!);
    expect([...manifestCommands].sort()).toEqual([...commands].sort());

    const allowPermissions = cap.permissions.filter((p) => p.startsWith("allow-")).sort();
    const expectedAllow = commands.map((command) => `allow-${command.replace(/_/g, "-")}`).sort();
    expect(allowPermissions).toEqual(expectedAllow);

    // services/tauri_api/* 中实际 invoke 的每个命令都必须已注册且已授权。
    const apiDir = resolve(root, "src/services/tauri_api");
    const invoked = new Set<string>();
    for (const file of readdirSync(apiDir)) {
      const text = readFileSync(resolve(apiDir, file), "utf8");
      for (const match of text.matchAll(/invoke(?:<[^>]+>)?\("([^"]+)"/g)) {
        invoked.add(match[1]!);
      }
    }
    expect(invoked.size).toBeGreaterThan(20);
    for (const command of invoked) {
      expect(commands, `command invoked by frontend but not registered: ${command}`).toContain(
        command,
      );
      expect(allowPermissions).toContain(`allow-${command.replace(/_/g, "-")}`);
    }
  });

  it("exposes only the allowlisted app commands via services/tauri_api/app.ts, with invoke only (no listen)", () => {
    const appSource = readFileSync(resolve(root, "src/services/tauri_api/app.ts"), "utf8");
    const commands = [...appSource.matchAll(/invoke<[^>]+>\("([^"]+)"/g)].map((m) => m[1]);
    expect([...commands].sort()).toEqual([...EXPECTED_APP_COMMANDS].sort());
    expect(commands).toHaveLength(EXPECTED_APP_COMMANDS.length);

    // app.ts 只允许 invoke（不订阅事件）。
    expect(appSource).toMatch(/\binvoke\s*</);
    expect(appSource).not.toMatch(/(?<![\w.])\blisten\s*[<(]/);
    expect(appSource).not.toMatch(/@tauri-apps\/api\/event/);

    // 高危命令绝不暴露。
    for (const forbidden of [
      "shell_execute",
      "read_text_file",
      "write_text_file",
      "http_request",
      "open_url",
      "execute_command",
    ]) {
      expect(commands).not.toContain(forbidden);
    }
  });

  it("keeps host IPC wrapper allowlisted and main.ts free of direct invoke", () => {
    const main = readFileSync(resolve(root, "src/main.ts"), "utf8");
    const invoked = [...main.matchAll(/invoke<[^>]+>\("([^"]+)"/g)].map((m) => m[1]);
    // IPC 集中在 services/tauri_api；页面/入口不得直接 invoke（PROJECT_STRUCTURE §4）。
    expect(invoked).toEqual([]);
    expect(main).not.toMatch(/(?<![\w.])\blisten\s*[<(]/);

    const wrapper = readFileSync(resolve(root, "src/services/tauri_api/hosts.ts"), "utf8");
    const commands = [...wrapper.matchAll(/invoke<[^>]+>\("([^"]+)"/g)].map((m) => m[1]);
    expect(commands).toContain("list_hosts");
    expect(commands).not.toContain("shell_execute");
    expect(commands).not.toContain("read_text_file");
  });

  it("keeps invoke/listen usage centralized in services/tauri_api only", () => {
    const offenders: string[] = [];
    for (const full of listSourceFiles(resolve(root, "src"))) {
      const text = readFileSync(full, "utf8");
      const relative = relativeToRoot(full);
      const centralized = relative.startsWith("src/services/tauri_api/");
      const uses = /(?<![\w.])\b(invoke|listen)\s*[<(]/.test(text);
      if (uses && !centralized) offenders.push(relative);
    }
    expect(offenders).toEqual([]);
  });
});

describe("无后台网络行为（RT-12-09）：仅 updateCheck.ts 允许发起请求", () => {
  const NETWORK_API =
    /(?:\bglobalThis\s*\.\s*fetch\b|\bwindow\s*\.\s*fetch\b|\bself\s*\.\s*fetch\b|\bfetch\s*\(|XMLHttpRequest|WebSocket|EventSource|sendBeacon)/;

  it("源码中只有 src/services/updateCheck.ts 使用网络 API，页面/组件不直接联网", () => {
    const users: string[] = [];
    for (const full of listSourceFiles(resolve(root, "src"))) {
      const text = readFileSync(full, "utf8");
      if (NETWORK_API.test(text)) users.push(relativeToRoot(full));
    }
    expect(users).toEqual(["src/services/updateCheck.ts"]);
  });

  it("updateCheck.ts 只引用官方 API/发布页，并固定 redirect:error / cache:no-store", () => {
    const updateSource = readFileSync(resolve(root, "src/services/updateCheck.ts"), "utf8");
    expect(updateSource).toContain("globalThis.fetch");
    expect(updateSource).toContain("redirect: \"error\"");
    expect(updateSource).toContain("cache: \"no-store\"");
    expect(updateSource).toContain("OFFICIAL_RELEASE_API_URL");
    expect(updateSource).not.toContain("XMLHttpRequest");
    expect(updateSource).not.toContain("sendBeacon");

    const urls = updateSource.match(/https?:\/\/[^\s"'`)]+/g) ?? [];
    expect(urls.length).toBeGreaterThan(0);
    const allowedPrefixes = [
      "https://api.github.com/repos/Wylnexus/auronex-remote-access-studio",
      "https://github.com/Wylnexus/auronex-remote-access-studio",
    ];
    for (const url of urls) {
      expect(url.startsWith("https://"), `non-https URL in updateCheck.ts: ${url}`).toBe(true);
      expect(
        allowedPrefixes.some((prefix) => url.startsWith(prefix)),
        `unexpected URL origin in updateCheck.ts: ${url}`,
      ).toBe(true);
    }
  });
});
