import { describe, expect, it } from "vitest";
import {
  emptyResult,
  findInLine,
  nextIndex,
  previousIndex,
  runFind,
  statusText,
  type FindOptions,
} from "../stores/findEngine";
import {
  FindTaskRunner,
  CANDIDATE_FIND_BATCH_LINES,
  runFindTask,
} from "../stores/findTask";

const opts = (query: string, caseSensitive = false, generation = 1): FindOptions => ({
  query,
  caseSensitive,
  generation,
});

describe("查找引擎：字面匹配与大小写（RT-08-02）", () => {
  it("默认不区分大小写", () => {
    const matches = findInLine("Error: ERROR at line", "error", false);
    expect(matches.map((m) => m.column)).toEqual([0, 7]);
    expect(matches.every((m) => m.text.toLowerCase() === "error")).toBe(true);
  });

  it("区分大小写时只匹配完全相同", () => {
    const matches = findInLine("Error: ERROR at line", "Error", true);
    expect(matches.map((m) => m.column)).toEqual([0]);
  });

  it("正则元字符按字面处理", () => {
    expect(findInLine("a.b a*b [x]", ".", false).map((m) => m.column)).toEqual([1]);
    expect(findInLine("a.b a*b [x]", "[x]", false)).toHaveLength(1);
    expect(findInLine("a.b a*b [x]", ".*", false)).toHaveLength(0);
  });

  it("空查询不匹配任何内容（RT-08-05）", () => {
    expect(findInLine("anything", "", false)).toEqual([]);
  });

  it("支持重叠匹配", () => {
    expect(findInLine("aaa", "aa", false).map((m) => m.column)).toEqual([0, 1]);
  });

  it("Unicode 字符按字符索引定位", () => {
    const matches = findInLine("中文测试 abc", "abc", false);
    expect(matches[0].column).toBe(5); // '中' '文' '测' '试' ' ' = 5 字符
  });
});

describe("查找引擎：导航与计数（RT-08-03/05）", () => {
  const snapshot = ["error one", "ok", "ERROR two", "error three"];
  const result = runFind(snapshot, opts("error"), 1);

  it("收集全部匹配并给出计数", () => {
    // 行 0 / 2 / 3 各一处（不区分大小写），共 3 处
    expect(result.matches).toHaveLength(3);
    expect(result.matches.map((m) => m.row)).toEqual([0, 2, 3]);
    expect(result.currentIndex).toBe(0);
    expect(result.state).toBe("complete");
  });

  it("下一项/上一项环绕", () => {
    const r = { ...result, currentIndex: 0 };
    expect(nextIndex(r)).toBe(1);
    expect(nextIndex({ ...r, currentIndex: r.matches.length - 1 })).toBe(0);
    expect(previousIndex(r)).toBe(r.matches.length - 1);
    expect(previousIndex({ ...r, currentIndex: 1 })).toBe(0);
  });

  it("无匹配时导航返回 -1（不误改滚动位置，RT-08-14）", () => {
    const none = runFind(snapshot, opts("zzz"), 1);
    expect(none.matches).toHaveLength(0);
    expect(none.currentIndex).toBe(-1);
    expect(nextIndex(none)).toBe(-1);
    expect(previousIndex(none)).toBe(-1);
  });

  it("空查询返回 idle", () => {
    expect(runFind(snapshot, opts(""), 1)).toEqual(emptyResult(1));
  });

  it("状态栏文案：计数/未找到/搜索中/不完整", () => {
    expect(statusText(result, opts("error"))).toBe("1/3");
    expect(statusText(runFind(snapshot, opts("zzz"), 1), opts("zzz"))).toBe("未找到");
    const searching = { ...result, state: "searching" as const };
    expect(statusText(searching, opts("error"))).toBe("搜索中…");
    const incomplete = { ...result, state: "incomplete" as const, truncated: true };
    expect(statusText(incomplete, opts("error"))).toBe("搜索中（结果不完整）");
    expect(statusText(result, opts(""))).toBe("");
  });

  it("generation 不匹配时不显示过期结果（RT-08-20）", () => {
    expect(statusText(result, opts("error", false, 2))).toBe("");
  });
});

describe("查找引擎：快照隔离（RT-08-01/06）", () => {
  it("只搜索传入的快照，不共享其它会话数据", () => {
    const sessionA = runFind(["alpha", "beta"], opts("alpha"), 1);
    const sessionB = runFind(["gamma"], opts("alpha"), 1);
    expect(sessionA.matches).toHaveLength(1);
    expect(sessionB.matches).toHaveLength(0);
  });

  it("缓冲淘汰/新输出后基于新快照重算（RT-08-06）", () => {
    const before = runFind(["error old"], opts("error"), 1);
    expect(before.matches).toHaveLength(1);
    const after = runFind(["ok", "error new"], opts("error"), 2);
    expect(after.matches).toHaveLength(1);
    expect(after.matches[0].row).toBe(1);
    expect(after.generation).toBe(2);
  });
});

describe("分批查找任务（RT-08-17~22）", () => {
  it("分批让出后仍返回完整结果", async () => {
    const snapshot = Array.from({ length: CANDIDATE_FIND_BATCH_LINES * 2 + 3 }, (_, i) =>
      i % 100 === 0 ? "error here" : "ok",
    );
    const result = await runFindTask(snapshot, opts("error"), () => false);
    expect(result.state).toBe("complete");
    expect(result.matches.length).toBe(6);
    expect(result.truncated).toBe(false);
  });

  it("取消后立即中止且不提交结果（RT-08-18）", async () => {
    const snapshot = Array.from({ length: CANDIDATE_FIND_BATCH_LINES * 2 }, () => "error");
    const result = await runFindTask(snapshot, opts("error"), () => true);
    expect(result.matches).toHaveLength(0);
    expect(result.generation).toBe(1);
  });

  it("超预算标记 incomplete，不误报未找到（RT-08-22）", async () => {
    const snapshot = Array.from({ length: CANDIDATE_FIND_BATCH_LINES * 3 }, () => "error");
    const result = await runFindTask(snapshot, opts("error"), () => false, 8, -1);
    expect(result.state).toBe("incomplete");
    expect(result.truncated).toBe(true);
    expect(result.matches.length).toBeGreaterThan(0);
  });

  it("异常被隔离为 error 状态，不抛出（RT-08-21）", async () => {
    const badSnapshot = null as unknown as string[];
    const result = await runFindTask(badSnapshot, opts("error"), () => false);
    expect(result.state).toBe("error");
    expect(result.matches).toEqual([]);
  });

  it("generation 变更使旧任务失效，过期结果不得提交（RT-08-10/20）", async () => {
    const runner = new FindTaskRunner();
    const oldOptions = runner.begin({ query: "error", caseSensitive: false });
    const oldResult = await runFindTask(["error"], oldOptions, runner.isCancelled(oldOptions.generation));
    // 查询变更 -> 新 generation
    const newOptions = runner.begin({ query: "warning", caseSensitive: false });
    expect(runner.submit(oldResult)).toBeNull();
    expect(newOptions.generation).toBe(oldOptions.generation + 1);
    const freshResult = await runFindTask(
      ["warning"],
      newOptions,
      runner.isCancelled(newOptions.generation),
    );
    expect(runner.submit(freshResult)).toEqual(freshResult);
  });

  it("在途任务在 generation 变更后被取消（RT-08-18）", async () => {
    const runner = new FindTaskRunner();
    const options = runner.begin({ query: "error", caseSensitive: false });
    const cancel = runner.isCancelled(options.generation);
    expect(cancel()).toBe(false);
    runner.begin({ query: "other", caseSensitive: false });
    expect(cancel()).toBe(true); // 旧任务谓词立即失效
  });

  it("close 使所有在途任务失效（RT-08-10）", async () => {
    const runner = new FindTaskRunner();
    const options = runner.begin({ query: "error", caseSensitive: false });
    const cancel = runner.isCancelled(options.generation);
    runner.close();
    expect(cancel()).toBe(true);
    expect(runner.submit(emptyResult(options.generation))).toBeNull();
  });

  it("不同 runner 实例互不干扰（每会话独立，RT-08-17）", () => {
    const a = new FindTaskRunner();
    const b = new FindTaskRunner();
    const optsA = a.begin({ query: "a", caseSensitive: false });
    b.begin({ query: "b", caseSensitive: false });
    b.close();
    // a 的任务不受 b 关闭影响
    expect(a.isCancelled(optsA.generation)()).toBe(false);
  });
});
