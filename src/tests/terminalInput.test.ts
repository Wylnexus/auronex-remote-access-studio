import { describe, expect, it } from "vitest";
import {
  classifyPaste,
  decodeOutput,
  describeConnectError,
  describeInputError,
  isPlainEnterKey,
  pasteConfirmMessage,
  PASTE_CONFIRM_CHARS,
} from "../stores/terminalInput";
import type { SshCommandError } from "../services/tauri_api/ssh";

describe("粘贴分类", () => {
  it("单行小文本直接粘贴", () => {
    expect(classifyPaste("ls -la")).toEqual({ kind: "paste" });
  });

  it("多行文本需要确认并显示行数", () => {
    const decision = classifyPaste("ls\ncd /tmp\npwd");
    expect(decision).toEqual({ kind: "confirm", lines: 3, chars: 14 });
  });

  it("超长文本需要确认并显示长度", () => {
    const long = "x".repeat(PASTE_CONFIRM_CHARS + 1);
    const decision = classifyPaste(long);
    expect(decision.kind).toBe("confirm");
    if (decision.kind === "confirm") {
      expect(decision.chars).toBe(PASTE_CONFIRM_CHARS + 1);
      expect(decision.lines).toBe(1);
    }
  });

  it("确认文案包含行数与字符数", () => {
    expect(pasteConfirmMessage(3, 16)).toBe("即将粘贴 3 行 / 16 字符，确认粘贴？");
  });
});

describe("base64 输出解码", () => {
  it("解码 UTF-8 字节", () => {
    // "hello\n" 的 base64
    const bytes = decodeOutput(btoa("hello\n"));
    expect(Array.from(bytes)).toEqual([104, 101, 108, 108, 111, 10]);
    expect(new TextDecoder().decode(bytes)).toBe("hello\n");
  });

  it("解码多字节 UTF-8（中文）", () => {
    const bytes = decodeOutput("57uI56uv"); // "终端" 的 UTF-8 base64
    expect(new TextDecoder().decode(bytes)).toBe("终端");
  });

  it("空输入为空数组", () => {
    expect(decodeOutput("").length).toBe(0);
  });
});

describe("输入错误提示映射", () => {
  const cases: Array<[SshCommandError, string]> = [
    [{ code: "input_queue_full", message: "输入队列已满" }, "输入队列已满，未发送"],
    [{ code: "session_ended", message: "" }, "会话已结束，请新建终端"],
    [{ code: "session_not_found", message: "" }, "会话已结束，请新建终端"],
    [{ code: "protocol_error", message: "" }, "发送失败（protocol_error）"],
  ];
  for (const [error, expected] of cases) {
    it(`映射 ${error.code}`, () => {
      expect(describeInputError(error)).toBe(expected);
    });
  }
});

describe("连接错误提示映射", () => {
  it("主机密钥未知/变更给出专文案", () => {
    expect(describeConnectError({ code: "host_key_unknown", message: "" })).toBe(
      "首次连接：请确认主机指纹",
    );
    expect(describeConnectError({ code: "host_key_changed", message: "" })).toBe(
      "主机密钥已变更，连接已阻断",
    );
  });

  it("认证失败透传后端消息（含剩余次数）", () => {
    expect(
      describeConnectError({
        code: "authentication_failed",
        message: "authentication failed; 2 attempt(s) remaining",
      }),
    ).toBe("authentication failed; 2 attempt(s) remaining");
  });

  it("未知代码回退到后端消息", () => {
    expect(describeConnectError({ code: "weird", message: "boom" })).toBe("boom");
    expect(describeConnectError({ code: "weird", message: "" })).toBe("连接失败（weird）");
  });

  it("提示文案不含秘密样关键词", () => {
    const messages = [
      describeInputError({ code: "input_queue_full", message: "" }),
      describeConnectError({ code: "authentication_failed", message: "" }),
      describeConnectError({ code: "host_key_changed", message: "" }),
    ];
    for (const message of messages) {
      expect(message.toLowerCase()).not.toContain("password");
      expect(message.toLowerCase()).not.toContain("secret");
    }
  });
});

describe("断开态回车重连键判定", () => {
  const base = { key: "Enter", metaKey: false, ctrlKey: false, shiftKey: false, altKey: false };
  it("仅无修饰键的 Enter 触发；带修饰键或其它键不触发", () => {
    expect(isPlainEnterKey(base)).toBe(true);
    expect(isPlainEnterKey({ ...base, metaKey: true })).toBe(false);
    expect(isPlainEnterKey({ ...base, ctrlKey: true })).toBe(false);
    expect(isPlainEnterKey({ ...base, shiftKey: true })).toBe(false);
    expect(isPlainEnterKey({ ...base, altKey: true })).toBe(false);
    expect(isPlainEnterKey({ ...base, key: "a" })).toBe(false);
    expect(isPlainEnterKey({ ...base, key: "NumpadEnter" })).toBe(false);
  });
});
