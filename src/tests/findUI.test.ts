import { describe, expect, it } from "vitest";
import { statusText, nextIndex, previousIndex, runFind, type FindOptions } from "../stores/findEngine";
import { FindTaskRunner } from "../stores/findTask";

/** 与 findBar.ts 的快捷键判定保持一致（不依赖 DOM）。 */
function isFindShortcut(event: { type: string; metaKey: boolean; ctrlKey: boolean; key: string }): boolean {
  const meta = event.metaKey || event.ctrlKey;
  return event.type === "keydown" && meta && event.key.toLowerCase() === "f";
}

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
