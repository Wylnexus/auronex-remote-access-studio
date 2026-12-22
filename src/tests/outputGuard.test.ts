import { describe, expect, it } from "vitest";
import {
  CANDIDATE_FLOOD_MAX_CHUNKS_PER_WINDOW,
  CANDIDATE_FLOOD_WINDOW_MS,
  OutputThrottle,
  enforceLineLimit,
  parseOsc52,
  stripDangerousSequences,
  truncateLongLine,
  TRUNCATION_MARK,
} from "../stores/outputGuard";

describe("OSC 52 剪贴板防护（RT-07-12）", () => {
  it("读剪贴板请求被忽略并标记", () => {
    // OSC 52 读请求是空 payload（清空语义在 OpenSSH 中为读前的擦除）
    const action = parseOsc52("52;c;");
    expect(action).toEqual({ kind: "needs-confirm", text: "" });
    expect(parseOsc52("52;?")).toEqual({ kind: "ignored", reason: "clipboard_read_blocked" });
  });

  it("写剪贴板返回 needs-confirm 而不直接写入", () => {
    const encoded = btoa("clipboard text");
    const action = parseOsc52(`52;c;${encoded}`);
    expect(action).toEqual({ kind: "needs-confirm", text: "clipboard text" });
  });

  it("非法 base64 被忽略", () => {
    expect(parseOsc52("52;c;!!!not-base64!!!")).toEqual({
      kind: "ignored",
      reason: "clipboard_read_blocked",
    });
  });

  it("非 OSC 52 返回 null", () => {
    expect(parseOsc52("0;title")).toBeNull();
    expect(parseOsc52("1337;RemoteHost=x")).toBeNull();
  });
});

describe("危险序列剥离（RT-07-13）", () => {
  it("剥离 OSC 52 整块并计数", () => {
    const osc = "\u001b]52;c;aGVsbG8=\u0007";
    const { text, osc52Blocked } = stripDangerousSequences(`before${osc}after`);
    expect(osc52Blocked).toBe(1);
    // 写请求保留无害占位供 UI 确认
    expect(text).toContain("__auronex_pending__");
    expect(text.startsWith("before")).toBe(true);
    expect(text.endsWith("after")).toBe(true);
  });

  it("剥离未终止的 OSC（防残片注入）", () => {
    const { text, osc52Blocked } = stripDangerousSequences("a\u001b]52;c;aGVsbG8=");
    expect(osc52Blocked).toBe(1);
    expect(text).toBe("a");
  });

  it("剥离 DCS/PM/APC 整块", () => {
    const { text } = stripDangerousSequences("a\u001bP1;2|data\u001b\\b\u001b^pm\u001b\\c\u001b_apc\u001b\\d");
    expect(text).toBe("abcd");
  });

  it("普通文本与允许的 CSI 原样保留", () => {
    const input = "\u001b[31mred\u001b[0m plain";
    expect(stripDangerousSequences(input).text).toBe(input);
  });

  it("普通 OSC 标题序列原样保留", () => {
    const input = "\u001b]0;my title\u0007rest";
    expect(stripDangerousSequences(input).text).toBe(input);
  });
});

describe("超长行截断（RT-07-19/20/23）", () => {
  it("不超限原样保留", () => {
    expect(truncateLongLine("short", 100)).toBe("short");
  });

  it("超限截断并加标记", () => {
    const long = "x".repeat(5000);
    const result = truncateLongLine(long, 4096);
    expect(result.length).toBe(4096 + TRUNCATION_MARK.length);
    expect(result.endsWith(TRUNCATION_MARK)).toBe(true);
  });

  it("enforceLineLimit 报告截断计数", () => {
    const { lines, truncatedCount } = enforceLineLimit(["ok", "y".repeat(5000), "ok"]);
    expect(lines.every((line) => line.length <= 4096 + TRUNCATION_MARK.length)).toBe(true);
    expect(truncatedCount).toBe(1);
    expect(lines[0]).toBe("ok");
  });
});

describe("输出洪泛节流（RT-07-21/22）", () => {
  it("批次合并小块直到达到批次字节预算", () => {
    const throttle = new OutputThrottle();
    for (let i = 0; i < 100; i += 1) throttle.push("chunk");
    const batch = throttle.takeBatch(0);
    expect(batch).not.toBeNull();
    expect(batch!.length).toBeGreaterThanOrEqual(100);
    expect(throttle.pendingCount()).toBe(0);
  });

  it("窗口内配额用尽时返回 null（继续接收不写入）", () => {
    const throttle = new OutputThrottle();
    for (let i = 0; i < CANDIDATE_FLOOD_MAX_CHUNKS_PER_WINDOW; i += 1) throttle.push("x");
    // 第一批耗尽窗口配额
    expect(throttle.takeBatch(0)).not.toBeNull();
    throttle.push("more");
    expect(throttle.takeBatch(10)).toBeNull(); // 同一窗口内
    // 新窗口恢复
    expect(throttle.takeBatch(CANDIDATE_FLOOD_WINDOW_MS + 1)).not.toBeNull();
  });

  it("丢弃显示缓存返回丢弃数并可产生警告（不断连）", () => {
    const throttle = new OutputThrottle();
    throttle.push("a");
    throttle.push("b");
    const dropped = throttle.dropPendingForMemoryPressure();
    expect(dropped).toBe(2);
    expect(throttle.pendingCount()).toBe(0);
    expect(throttle.takeDropWarning()).toBe(2);
    expect(throttle.takeDropWarning()).toBe(0);
  });
});
