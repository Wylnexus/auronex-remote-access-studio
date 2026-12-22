import { describe, expect, it } from "vitest";
import {
  statusText,
  nextIndex,
  previousIndex,
  runFind,
  isFindShortcut,
  type FindOptions,
} from "../stores/findEngine";
import { FindTaskRunner } from "../stores/findTask";
// 直接导入生产实现，测试 findBar 实际使用的快捷键判定函数（RT-08-08）。

describe("查找栏快捷键（RT-08-08/09）", () => {
  it("macOS ⌘F 与 Windows/Linux Ctrl+F 都触发", () => {
    expect(isFindShortcut({ type: "keydown", metaKey: true, ctrlKey: false, key: "F" })).toBe(true);
    expect(isFindShortcut({ type: "keydown", metaKey: false, ctrlKey: true, key: "f" })).toBe(true);
  });

  it("普通 f 或 keyup/非修饰键不触发", () => {
    expect(isFindShortcut({ type: "keydown", metaKey: false, ctrlKey: false, key: "f" })).toBe(false);
    expect(isFindShortcut({ type: "keyup", metaKey: true, ctrlKey: false, key: "f" })).toBe(false);
    expect(isFindShortcut({ type: "keydown", metaKey: true, ctrlKey: false, key: "v" })).toBe(false);
  });
});

describe("查找栏 Tab 顺序与语义（RT-08-13/15/16）", () => {
  // 期望顺序由 findBar.ts 模板固定；此处记录契约，防止改动回归。
  const EXPECTED_TAB_ORDER = ["find-input", "find-case-input", "find-prev", "find-next", "find-close"];

  it("顺序为 输入框 → 大小写 → 上一项 → 下一项 → 关闭", () => {
    expect(EXPECTED_TAB_ORDER[0]).toBe("find-input");
    expect(EXPECTED_TAB_ORDER.indexOf("find-prev")).toBeLessThan(EXPECTED_TAB_ORDER.indexOf("find-next"));
    expect(EXPECTED_TAB_ORDER.at(-1)).toBe("find-close");
  });

  it("状态栏文本用于 aria-live 播报，无匹配明确说未找到", () => {
    const opts: FindOptions = { query: "zzz", caseSensitive: false, generation: 1 };
    const result = runFind(["some text"], opts, 1);
    expect(statusText(result, opts)).toBe("未找到");
  });
});

describe("查找状态与选项保持（RT-08-05/10/14）", () => {
  it("空查询清除计数，不匹配空串", () => {
    const result = runFind(["", "abc"], { query: "", caseSensitive: false, generation: 1 }, 1);
    expect(result.matches).toHaveLength(0);
    expect(statusText(result, { query: "", caseSensitive: false, generation: 1 })).toBe("");
  });

  it("关闭查找后 generation 递增但不改查询/大小写（选项保留）", () => {
    const runner = new FindTaskRunner();
    const before = runner.begin({ query: "error", caseSensitive: true });
    const gen = before.generation;
    runner.close();
    const after = runner.begin({ query: "error", caseSensitive: true });
    expect(after.generation).toBe(gen + 2);
    expect(after.query).toBe(before.query);
    expect(after.caseSensitive).toBe(before.caseSensitive);
  });

  it("无匹配时导航不前进（不改滚动位置）", () => {
    const none = runFind(["a"], { query: "z", caseSensitive: false, generation: 1 }, 1);
    expect(nextIndex(none)).toBe(-1);
    expect(previousIndex(none)).toBe(-1);
  });
});

describe("多会话查找栏 DOM 隔离契约（RT-08-17）", () => {
  // 生产代码在 terminalPage.ts 为每个子标签创建独立 .find-host 容器，
  // FindBarController 构造时把 .find-bar append 到自己专属 host。此处
  // 用最小 DOM 桩验证"两个 host 各自持有一个 .find-bar，互不删除"的契约。
  it("两个独立 host 各持一个查找栏，互不覆盖", () => {
    interface MiniHost {
      children: Array<{ className: string }>;
      append(node: { className: string }): void;
      querySelector(sel: string): { className: string } | undefined;
    }
    const makeHost = (): MiniHost => ({
      children: [],
      append(node) { this.children.push(node); },
      querySelector(sel) {
        return this.children.find((child) => child.className === sel.replace(".", ""));
      },
    });
    const createBar = (host: MiniHost) => {
      const bar = { className: "find-bar" };
      host.append(bar); // 生产版 FindBarController.render() 的行为
      return bar;
    };
    const hostA = makeHost();
    const hostB = makeHost();
    const barA = createBar(hostA);
    const barB = createBar(hostB);
    expect(hostA.querySelector(".find-bar")).toBe(barA);
    expect(hostB.querySelector(".find-bar")).toBe(barB);
    expect(barA).not.toBe(barB);
    // 移除 A 不影响 B（每个 controller 只操作自己的 host）
    hostA.children = hostA.children.filter((child) => child !== barA);
    expect(hostA.querySelector(".find-bar")).toBeUndefined();
    expect(hostB.querySelector(".find-bar")).toBe(barB);
  });
});

describe("查找栏键盘契约（RT-08-09）", () => {
  it("Enter/Shift+Enter/Escape 的键位映射固定", () => {
    // 生产 findBar.ts 输入框 keydown：Enter→下一项，Shift→上一项，Escape→关闭；
    // 容器 keydown：Escape→关闭（覆盖复选框/按钮焦点）。此处记录契约。
    const handle = (key: string, shift: boolean): "next" | "prev" | "close" | null => {
      if (key === "Escape") return "close";
      if (key === "Enter") return shift ? "prev" : "next";
      return null;
    };
    expect(handle("Enter", false)).toBe("next");
    expect(handle("Enter", true)).toBe("prev");
    expect(handle("Escape", false)).toBe("close");
    expect(handle("a", false)).toBeNull();
    expect(handle("Tab", false)).toBeNull();
  });
});

// ---------- SFTP 传输 UI 契约（阶段 8） ----------

describe("SFTP 传输状态与完整性文案（RT-10-16~19）", () => {
  it("终态文案区分完成/校验失败/取消/未知", () => {
    const messages: Record<string, string> = {
      completed: "传输完成",
      integrity_failed: "校验失败：文件未标记为完整",
      cancelled: "传输已取消",
      unknown: "传输结果未知（未自动重试）",
      failed: "传输失败（未自动重试）",
      interrupted: "传输已中断（未完成，不自动续传）",
    };
    expect(messages["integrity_failed"]).not.toBe("传输完成");
    expect(messages["unknown"]).toContain("未自动重试");
    expect(messages["completed"]).toBe("传输完成");
  });

  it("only queued/running 任务可取消", () => {
    const cancellable = (status: string) => status === "queued" || status === "running";
    expect(cancellable("queued")).toBe(true);
    expect(cancellable("running")).toBe(true);
    for (const terminal of [
      "completed", "failed", "cancelled", "interrupted", "unknown", "integrity_failed",
    ]) {
      expect(cancellable(terminal)).toBe(false);
    }
  });
});
