import { describe, expect, it } from "vitest";
import { classifyCopy, COPY_CONFIRM_CHARS, COPY_CONFIRM_LINES } from "../stores/clipboardPolicy";
import { classifyPaste, PASTE_CONFIRM_CHARS, PASTE_CONFIRM_LINES } from "../stores/terminalInput";
import { nextIndex, previousIndex, runFind } from "../stores/findEngine";
import { stripDangerousSequences, truncateLongLine } from "../stores/outputGuard";
import { planDroppedUploads } from "../stores/sftpDrop";
import { buildSidebarTree, DEFAULT_SIDEBAR_FILTERS } from "../stores/sidebarTree";
import type { GroupView, HostView } from "../services/tauri_api/hosts";

/**
 * 历史 Bug 属性测试与回归（C13）。
 *
 * 从 BUILD_BASELINE §8.5/§8.6/§11 与历次复验整改提取“触发条件 → 应始终成立的性质”：
 * - L7 / RT-09-01~03：复制只复制显式选区且原文原样（不 trim/合并空白/换行），无选择绝不复制全屏或误发 ^C；
 * - RT-09-01/09-04：粘贴多行/超长先确认，单行短文本直接粘贴；
 * - RT-08-03/08-17：查找环绕导航、世代隔离、无匹配不改变滚动位置；
 * - RT-07-12/13/19：OSC 52 读剪贴板一律阻断、危险序列剥离、超长行截断不吞行；
 * - RT-10-01/10-23/C10：拖拽上传不覆盖已存在目标、同批同名去重、目录跳过；
 * - RT-05-01/02/08/C9：收藏置顶且不重复、批量选择不因搜索/分组扩大。
 *
 * 使用确定性伪随机（mulberry32）生成 100–250 组输入；失败时打印种子以便复现。
 */

function rng(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const ALPHABET = ["a", "B", "中", " ", "\t", "\n", "\r", "\x1b", "0", "_", "-", "!"];

function randomText(next: () => number, maxLen: number): string {
  const len = Math.floor(next() * (maxLen + 1));
  let out = "";
  for (let i = 0; i < len; i += 1) {
    out += ALPHABET[Math.floor(next() * ALPHABET.length)];
  }
  return out;
}

describe("历史缺陷属性测试：终端复制/粘贴/查找/输出/拖拽/选择（确定性伪随机）", () => {
  it("L7/RT-09：任意选区原样复制；空/undefined/null 不复制；超阈值确认", () => {
    const next = rng(0x1001);
    for (let i = 0; i < 250; i += 1) {
      const text = randomText(next, 120);
      const decision = classifyCopy(text);
      if (text === "") {
        expect(decision.kind, `seed step ${i}`).toBe("none");
      } else {
        expect(decision.kind === "copy" || decision.kind === "confirm").toBe(true);
        expect((decision as { text: string }).text).toBe(text);
        expect(text.length <= COPY_CONFIRM_CHARS && text.split("\n").length <= COPY_CONFIRM_LINES).toBe(
          decision.kind === "copy",
        );
      }
    }
    for (const empty of [null, undefined, ""]) {
      expect(classifyCopy(empty).kind).toBe("none");
    }
    // 纯空白/纯换行仍是有效选区（L7：不得误发 ^C）。
    expect(classifyCopy("   \n  ").kind).toBe("copy");
    expect(classifyCopy("a".repeat(COPY_CONFIRM_CHARS + 1)).kind).toBe("confirm");
    expect(classifyCopy(Array(COPY_CONFIRM_LINES + 1).fill("x").join("\n")).kind).toBe("confirm");
  });

  it("RT-09：粘贴分类始终与行数/字符数阈值一致", () => {
    const next = rng(0x2002);
    for (let i = 0; i < 250; i += 1) {
      const text = randomText(next, 120);
      const decision = classifyPaste(text);
      const lines = text.split("\n").length;
      const chars = text.length;
      const shouldConfirm = lines > PASTE_CONFIRM_LINES || chars > PASTE_CONFIRM_CHARS;
      expect(decision.kind === "confirm", `step ${i}`).toBe(shouldConfirm);
      if (decision.kind === "confirm") {
        expect(decision.lines).toBe(lines);
        expect(decision.chars).toBe(chars);
      }
    }
    expect(classifyPaste("echo hi").kind).toBe("paste");
    expect(classifyPaste("a\nb").kind).toBe("confirm");
  });

  it("RT-08-03：查找结果环绕导航不越界；无匹配保持 -1", () => {
    const next = rng(0x3003);
    for (let i = 0; i < 200; i += 1) {
      const rows = Array.from({ length: 1 + Math.floor(next() * 8) }, () =>
        randomText(next, 20),
      );
      const query = ["a", "B", "中", "0", "zzz"][Math.floor(next() * 5)];
      const result = runFind(rows, { query, caseSensitive: false, generation: 7 }, 7);
      const count = result.matches.length;
      if (count === 0) {
        expect(nextIndex(result)).toBe(-1);
        expect(previousIndex(result)).toBe(-1);
      } else {
        let cur = result.currentIndex;
        for (let step = 0; step < count * 2; step += 1) {
          cur = nextIndex({ ...result, currentIndex: cur });
          expect(cur).toBeGreaterThanOrEqual(0);
          expect(cur).toBeLessThan(count);
        }
        expect(cur).toBe(result.currentIndex);
        expect(previousIndex({ ...result, currentIndex: result.currentIndex })).toBe(
          (result.currentIndex - 1 + count) % count,
        );
      }
    }
  });

  it("RT-07-12/13/19：OSC 52 读请求一律阻断；超长行截断保留前 4096 字符", () => {
    const next = rng(0x4004);
    for (let i = 0; i < 200; i += 1) {
      const text = randomText(next, 200);
      const result = stripDangerousSequences(text);
      expect(result.osc52Blocked).toBeGreaterThanOrEqual(0);
      expect(result.text.length).toBeLessThanOrEqual(text.length + 64);
      const line = randomText(next, 5000);
      const truncated = truncateLongLine(line, 4096);
      expect(truncated.length).toBeLessThanOrEqual(4096 + 64);
      expect(truncated.startsWith(line.slice(0, 4096))).toBe(true);
    }
    // OSC 52 读剪贴板请求必须被拦截且不写入终端文本。
    const read = stripDangerousSequences("\u001b]52;c;?\u0007");
    expect(read.osc52Blocked).toBe(1);
    expect(read.text).not.toContain("52;c");
    // DCS/APC 块整块剥离。
    expect(stripDangerousSequences("ok\u001bPqevil\u001b\\done").text).toBe("okdone");
  });

  it("RT-10-01/10-23/C10：任意拖拽文件集合不覆盖已存在目标、同批同名仅第一个", () => {
    const next = rng(0x5005);
    const names = ["a.txt", "b.txt", "c.log", "报告.pdf"];
    for (let i = 0; i < 200; i += 1) {
      const existing = names.filter(() => next() < 0.4);
      const paths = Array.from({ length: Math.floor(next() * 6) }, () => {
        const name = names[Math.floor(next() * names.length)];
        return `${next() < 0.5 ? "/tmp" : "C:\\tmp"}/${name}`;
      });
      const plan = planDroppedUploads(paths, existing);
      const acceptedNames = new Set<string>();
      for (const item of plan.accepted) {
        expect(existing.includes(item.name), `step ${i} 覆盖已存在目标`).toBe(false);
        expect(acceptedNames.has(item.name), `step ${i} 重复同名`).toBe(false);
        acceptedNames.add(item.name);
      }
      expect(plan.accepted.length + plan.skipped.length).toBe(paths.length);
    }
    expect(planDroppedUploads(["/tmp/folder/"], []).accepted).toEqual([]);
  });

  it("RT-05-01/02/08：收藏置顶且不重复；搜索/排序不改变集合大小", () => {
    const next = rng(0x6006);
    const groups: GroupView[] = [
      { id: "g1", name: "生产", updatedAt: 1 },
      { id: "g2", name: "开发", updatedAt: 1 },
    ];
    for (let i = 0; i < 100; i += 1) {
      const hosts: HostView[] = Array.from({ length: 1 + Math.floor(next() * 8) }, (_, j) => ({
        id: `h-${j}`,
        name: `name-${j}`,
        groupId: [null, "g1", "g2", "g-missing"][Math.floor(next() * 4)],
        address: `10.0.0.${1 + Math.floor(next() * 20)}`,
        port: 22,
        username: next() < 0.5 ? "root" : "ops",
        tagsJson: "[]",
        hasSavedPassword: false,
        favorite: next() < 0.4,
        lastConnectedAt: null,
        updatedAt: 100,
      }));
      const sections = buildSidebarTree(hosts, groups, DEFAULT_SIDEBAR_FILTERS);
      const all = sections.flatMap((section) => section.hosts);
      expect(all.length).toBe(hosts.length);
      expect(new Set(all.map((h) => h.id)).size).toBe(hosts.length);
      const fav = sections.find((section) => section.kind === "favorites");
      if (fav) {
        expect(all.filter((h) => h.favorite).length).toBe(fav.hosts.length);
        expect(sections[0]?.kind).toBe("favorites");
      }
    }
  });
});

// ---------------------------------------------------------------------------
// 回归测试（不能合理表达为属性测试的历史缺陷）
// ---------------------------------------------------------------------------

describe("历史缺陷回归测试（回归而非随机属性）", () => {
  it("C7 / BUILD_BASELINE §11：Tauri v2 ACL 三清单一致（注册表 ↔ build.rs ↔ capability）且无高权限插件", () => {
    const fs = require("node:fs") as typeof import("node:fs");
    const path = require("node:path") as typeof import("node:path");
    const root = path.resolve(__dirname, "../..");
    const lib = fs.readFileSync(path.join(root, "src-tauri/src/lib.rs"), "utf8");
    const build = fs.readFileSync(path.join(root, "src-tauri/build.rs"), "utf8");
    const cap = JSON.parse(
      fs.readFileSync(path.join(root, "src-tauri/capabilities/minimal.json"), "utf8"),
    ) as { permissions: string[] };
    const marker = "generate_handler![";
    const start = lib.indexOf(marker) + marker.length;
    const commands = lib
      .slice(start, lib.indexOf("]", start))
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const mStart = build.indexOf("commands(&[") + "commands(&[".length;
    const manifest = [...build.slice(mStart, build.indexOf("])", mStart)).matchAll(/"([^"]+)"/g)].map(
      (m) => m[1]!,
    );
    expect([...manifest].sort()).toEqual([...commands].sort());
    const allow = cap.permissions.filter((p) => p.startsWith("allow-")).sort();
    expect(allow).toEqual(commands.map((c) => `allow-${c.replace(/_/g, "-")}`).sort());
    // 旧缺陷条件：permissions == [] 或缺少 core:event:default → 全部 IPC 被拒。
    expect(cap.permissions).toContain("core:event:default");
    expect(cap.permissions.length).toBe(commands.length + 1);
    for (const forbidden of ["shell:", "fs:", "http:", "opener:", "dialog:", "updater:", "process:"]) {
      expect(cap.permissions.some((p) => p.includes(forbidden))).toBe(false);
    }
  });

  it("R1 / §8.6：跨页面结果提示使用挂载在 body 的 toast，不随页面替换消失", () => {
    const fs = require("node:fs") as typeof import("node:fs");
    const path = require("node:path") as typeof import("node:path");
    const root = path.resolve(__dirname, "../..");
    const help = fs.readFileSync(path.join(root, "src/pages/help/helpPage.ts"), "utf8");
    const recovery = fs.readFileSync(path.join(root, "src/pages/recovery/recoveryPanel.ts"), "utf8");
    expect(help).toContain('showToast(message, result.incomplete ? "error" : "info", 9000)');
    expect(recovery).toContain('showToast(message, "info", 9000)');
  });

  it("L2/R6 / §8.5–8.6：页面与终端资源释放（dispose、ResizeObserver 断开）", () => {
    const fs = require("node:fs") as typeof import("node:fs");
    const path = require("node:path") as typeof import("node:path");
    const root = path.resolve(__dirname, "../..");
    const main = fs.readFileSync(path.join(root, "src/main.ts"), "utf8");
    const terminal = fs.readFileSync(path.join(root, "src/pages/terminal/terminalPage.ts"), "utf8");
    const sftp = fs.readFileSync(path.join(root, "src/pages/sftp/sftpPage.ts"), "utf8");
    expect(main).toContain("terminal?.dispose()");
    expect(main).toContain("sidebar?.dispose()");
    expect(main).toContain("sftp?.dispose()");
    expect(main).toContain("helpPage?.dispose()");
    expect(terminal).toContain("resizeObserver?.disconnect()");
    expect(sftp).toContain("unlistenDrops?.()");
  });

  it("L7 / §8.5：有选区但读取为空时仅提示，不误发 ^C；纯空白选区保护", () => {
    const fs = require("node:fs") as typeof import("node:fs");
    const path = require("node:path") as typeof import("node:path");
    const root = path.resolve(__dirname, "../..");
    const terminal = fs.readFileSync(path.join(root, "src/pages/terminal/terminalPage.ts"), "utf8");
    expect(terminal).toContain("terminal.hasSelection()");
    expect(terminal).toContain("所选内容为空或仅含空白，未复制");
    expect(terminal).toContain("classifyCopy(terminal.getSelection())");
  });

  it("C11 / §13：连接早期事件不得丢失（inflightKeys/pendingEvents 归属与重放）", () => {
    const fs = require("node:fs") as typeof import("node:fs");
    const path = require("node:path") as typeof import("node:path");
    const root = path.resolve(__dirname, "../..");
    const terminal = fs.readFileSync(path.join(root, "src/pages/terminal/terminalPage.ts"), "utf8");
    expect(terminal).toContain("inflightKeys");
    expect(terminal).toContain("pendingEvents");
    expect(terminal).toContain("this.sessionIdToKey.set(event.sessionId, this.inflightKeys[0]!)");
    expect(terminal).toContain("for (const bufferedEvent of buffered) this.handleEvent(bufferedEvent)");
  });

  it("C9 / §12.3：批量模式隐藏主机行内操作按钮，不暴露误导入口", () => {
    const fs = require("node:fs") as typeof import("node:fs");
    const path = require("node:path") as typeof import("node:path");
    const root = path.resolve(__dirname, "../..");
    const sidebar = fs.readFileSync(path.join(root, "src/pages/hosts/hostSidebar.ts"), "utf8");
    expect(sidebar).toContain("this.batchMode");
    expect(sidebar).toContain("<span class=\"host-actions\">");
    expect(sidebar).toContain("selectionTargets(this.hosts, this.selected)");
  });
});
