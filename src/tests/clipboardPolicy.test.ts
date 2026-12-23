import { describe, expect, it } from "vitest";
import {
  COPY_CONFIRM_CHARS,
  COPY_CONFIRM_LINES,
  classifyCopy,
  copyConfirmMessage,
} from "../stores/clipboardPolicy";

// 纯逻辑测试：复制策略只做分类，不访问剪贴板、不修改文本。
// 契约：chars = selection.length；lines = selection.split("\n").length；
// 任一指标“严格大于”阈值才确认（等于阈值不确认）。

describe("classifyCopy 无选择（RT-09-01）", () => {
  it("空串/undefined/null → none（不复制、不访问剪贴板）", () => {
    expect(classifyCopy("")).toEqual({ kind: "none" });
    expect(classifyCopy(undefined)).toEqual({ kind: "none" });
    expect(classifyCopy(null)).toEqual({ kind: "none" });
  });

  it("none 决策不携带任何文本，避免调用方误复制全屏", () => {
    for (const selection of ["", undefined, null]) {
      const decision = classifyCopy(selection);
      expect(decision.kind).toBe("none");
      expect("text" in decision).toBe(false);
    }
  });
});

describe("classifyCopy 原样保留空白与换行（RT-09-02）", () => {
  it("纯空白是有效选择 → copy，且不被 trim 成空串", () => {
    for (const selection of [" ", "   ", "\t", " \t \n ", "\n", "\n\n"]) {
      const decision = classifyCopy(selection);
      expect(decision.kind).toBe("copy");
      if (decision.kind === "copy") expect(decision.text).toBe(selection);
    }
  });

  it("首尾空格、首尾空行、制表符全部原样保留", () => {
    const samples = [
      "  leading and trailing  ",
      "\n\nline\n\n",
      "\tindented\t\twith\ttabs\t",
      "  \t  ",
      "a\r\nb\r\n",
      "line1\n\n\nline2",
      "CJK 中文　全角空格　",
      "emoji 😀🚀 保留",
    ];
    for (const selection of samples) {
      const decision = classifyCopy(selection);
      expect(decision.kind).toBe("copy");
      if (decision.kind === "copy") {
        expect(decision.text).toBe(selection);
        expect(decision.text.length).toBe(selection.length);
      }
    }
  });

  it("confirm 决策同样原样携带文本，不修改内容", () => {
    const selection = `  ${"x".repeat(10)}  \n\n\t`;
    expect(selection.length).toBeLessThanOrEqual(COPY_CONFIRM_CHARS);
    const big = `${"  \t\n".repeat(40)}${"x".repeat(COPY_CONFIRM_CHARS + 5)}  `;
    const decision = classifyCopy(big);
    expect(decision.kind).toBe("confirm");
    if (decision.kind === "confirm") {
      expect(decision.text).toBe(big);
      expect(decision.chars).toBe(big.length);
      expect(decision.lines).toBe(big.split("\n").length);
    }
  });

  it("文本中包含 NUL、回车、Unicode 行分隔符等字符时不被改写", () => {
    const selection = "a\u0000b\rc\u2028d\u2029e\nf\tg";
    const decision = classifyCopy(selection);
    expect(decision.kind).toBe("copy");
    if (decision.kind === "copy") expect(decision.text).toBe(selection);
  });
});

describe("classifyCopy 计数规则（中文/emoji）", () => {
  it("chars 使用 selection.length（UTF-16 码元），中文每字计 1、常见 emoji 计 2", () => {
    expect(classifyCopy("中文").kind).toBe("copy");
    expect(classifyCopy("😀").kind).toBe("copy");

    const emojiAtLimit = `${"😀".repeat(COPY_CONFIRM_CHARS / 2)}`;
    expect(emojiAtLimit.length).toBe(COPY_CONFIRM_CHARS);
    expect(classifyCopy(emojiAtLimit).kind).toBe("copy");

    const emojiOverLimit = `${emojiAtLimit}😀`;
    expect(emojiOverLimit.length).toBe(COPY_CONFIRM_CHARS + 2);
    const over = classifyCopy(emojiOverLimit);
    expect(over.kind).toBe("confirm");
    if (over.kind === "confirm") {
      expect(over.chars).toBe(COPY_CONFIRM_CHARS + 2);
      expect(over.lines).toBe(1);
    }
  });

  it("lines = split(\\n).length：末尾换行额外计一行", () => {
    const noTrailing = "a\nb";
    const trailing = "a\nb\n";
    const two = classifyCopy(noTrailing);
    const three = classifyCopy(trailing);
    if (two.kind !== "copy" || three.kind !== "copy") throw new Error("expected copy");
    expect(classifyCopy("x".repeat(1)).kind).toBe("copy");
    // 通过 confirm 决策直接观察行数计数（构造超字符数但行数固定的文本）。
    const longOneLine = "x".repeat(COPY_CONFIRM_CHARS + 1);
    const decision = classifyCopy(longOneLine);
    expect(decision.kind).toBe("confirm");
    if (decision.kind === "confirm") {
      expect(decision.chars).toBe(COPY_CONFIRM_CHARS + 1);
      expect(decision.lines).toBe(1);
    }
    const withTrailingNewline = `${longOneLine}\n`;
    const trailingDecision = classifyCopy(withTrailingNewline);
    if (trailingDecision.kind !== "confirm") throw new Error("expected confirm");
    expect(trailingDecision.lines).toBe(2);
    expect(trailingDecision.chars).toBe(COPY_CONFIRM_CHARS + 2);
  });
});

describe("classifyCopy 阈值边界（RT-09-03）", () => {
  it("字符数：=10,000 不确认；10,001 确认", () => {
    expect(COPY_CONFIRM_CHARS).toBe(10_000);
    const exact = "a".repeat(COPY_CONFIRM_CHARS);
    const exactDecision = classifyCopy(exact);
    expect(exactDecision.kind).toBe("copy");
    if (exactDecision.kind === "copy") expect(exactDecision.text).toBe(exact);

    const over = "a".repeat(COPY_CONFIRM_CHARS + 1);
    const overDecision = classifyCopy(over);
    expect(overDecision.kind).toBe("confirm");
    if (overDecision.kind === "confirm") {
      expect(overDecision.chars).toBe(COPY_CONFIRM_CHARS + 1);
      expect(overDecision.lines).toBe(1);
      expect(overDecision.text).toBe(over);
    }
  });

  it("行数：200 行不确认；201 行确认", () => {
    expect(COPY_CONFIRM_LINES).toBe(200);
    const exact = Array.from({ length: COPY_CONFIRM_LINES }, (_, i) => `${i}`).join("\n");
    expect(exact.length).toBeLessThan(COPY_CONFIRM_CHARS);
    expect(exact.split("\n").length).toBe(COPY_CONFIRM_LINES);
    const exactDecision = classifyCopy(exact);
    expect(exactDecision.kind).toBe("copy");
    if (exactDecision.kind === "copy") expect(exactDecision.text).toBe(exact);

    const over = Array.from({ length: COPY_CONFIRM_LINES + 1 }, (_, i) => `${i}`).join("\n");
    expect(over.length).toBeLessThan(COPY_CONFIRM_CHARS);
    expect(over.split("\n").length).toBe(COPY_CONFIRM_LINES + 1);
    const overDecision = classifyCopy(over);
    expect(overDecision.kind).toBe("confirm");
    if (overDecision.kind === "confirm") {
      expect(overDecision.lines).toBe(COPY_CONFIRM_LINES + 1);
      expect(overDecision.chars).toBe(over.length);
      expect(overDecision.text).toBe(over);
    }
  });

  it("200 行末尾再加一个换行 → 201 行 → 确认", () => {
    const lines = Array.from({ length: COPY_CONFIRM_LINES }, (_, i) => `line${i}`).join("\n");
    expect(classifyCopy(lines).kind).toBe("copy");
    const withTrailing = `${lines}\n`;
    expect(withTrailing.split("\n").length).toBe(COPY_CONFIRM_LINES + 1);
    const decision = classifyCopy(withTrailing);
    expect(decision.kind).toBe("confirm");
    if (decision.kind === "confirm") expect(decision.lines).toBe(COPY_CONFIRM_LINES + 1);
  });

  it("字符与行数任一超限即确认（两项独立判定）", () => {
    // 行数超限但字符数很少 → confirm
    const manyLines = "\n".repeat(COPY_CONFIRM_LINES);
    expect(manyLines.length).toBe(COPY_CONFIRM_LINES);
    expect(classifyCopy(manyLines).kind).toBe("confirm");
    // 字符数超限但只有 1 行 → confirm
    expect(classifyCopy("x".repeat(COPY_CONFIRM_CHARS + 1)).kind).toBe("confirm");
    // 两项都未超限 → copy
    const bothUnder = `${Array.from({ length: COPY_CONFIRM_LINES }, () => "a").join("\n")}`;
    expect(bothUnder.length).toBeLessThan(COPY_CONFIRM_CHARS);
    expect(classifyCopy(bothUnder).kind).toBe("copy");
  });
});

describe("copyConfirmMessage", () => {
  it("包含行数、字符数与确认语义（中文）", () => {
    const message = copyConfirmMessage(12_345, 321);
    expect(message).toContain("12345");
    expect(message).toContain("321");
    expect(message).toContain("确认");
    expect(message).toContain("复制");
    expect(message).toContain("剪贴板");
  });

  it("不同数值生成可区分文案，不写死常量", () => {
    expect(copyConfirmMessage(10_001, 1)).not.toBe(copyConfirmMessage(20_000, 500));
    expect(copyConfirmMessage(10_001, 1)).toContain("1");
    expect(copyConfirmMessage(10_001, 1)).toContain("10001");
  });
});
