import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");

describe("stage 1 security configuration", () => {
  it("ships a strict production CSP with no remote script sources", () => {
    const html = readFileSync(resolve(root, "index.html"), "utf8");
    const match = html.match(/Content-Security-Policy"\s+content="([^"]+)"/);
    expect(match).not.toBeNull();
    const csp = match![1];
    expect(csp).toContain("default-src 'self'");
    expect(csp).toContain("script-src 'self'");
    expect(csp).toContain("object-src 'none'");
    expect(csp).toContain("frame-src 'none'");
    expect(csp).not.toMatch(/script-src[^;]*https?:/);
  });

  it("keeps the Tauri capability free of shell, fs, http and opener permissions", () => {
    const cap = JSON.parse(
      readFileSync(resolve(root, "src-tauri/capabilities/minimal.json"), "utf8"),
    ) as { permissions: string[] };
    expect(cap.permissions).toEqual([]);
  });

  it("exposes only the single allowlisted command to the frontend", () => {
    const main = readFileSync(resolve(root, "src/main.ts"), "utf8");
    const invoked = [...main.matchAll(/invoke<[^>]+>\("([^"]+)"/g)].map((m) => m[1]);
    // IPC is centralized in services/tauri_api; no component or page calls
    // `invoke` directly (PROJECT_STRUCTURE §4).
    expect(invoked).toEqual([]);
    const wrapper = readFileSync(
      resolve(root, "src/services/tauri_api/hosts.ts"),
      "utf8",
    );
    const commands = [...wrapper.matchAll(/invoke<[^>]+>\("([^"]+)"/g)].map((m) => m[1]);
    expect(commands).toContain("list_hosts");
    expect(commands).not.toContain("shell_execute");
    expect(commands).not.toContain("read_text_file");
  });

  it("keeps invoke/listen usage centralized in services/tauri_api only", () => {
    const offenders: string[] = [];
    const scan = (dir: string): void => {
      for (const entry of readdirSync(dir)) {
        const full = resolve(dir, entry);
        if (statSync(full).isDirectory()) {
          scan(full);
        } else if (full.endsWith(".ts") && !full.includes(".test.ts")) {
          const text = readFileSync(full, "utf8");
          const relative = full.slice(root.length + 1);
          const centralized = relative.startsWith("src/services/tauri_api/");
          const uses = /(?<![\w.])\b(invoke|listen)\s*[<(]/.test(text);
          if (uses && !centralized) offenders.push(relative);
        }
      }
    };
    scan(resolve(root, "src"));
    expect(offenders).toEqual([]);
  });
});
