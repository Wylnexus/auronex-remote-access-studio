import { describe, expect, it } from "vitest";
import { decodeOutput } from "../stores/terminalInput";
import { OutputThrottle, stripDangerousSequences, truncateLongLine } from "../stores/outputGuard";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

/**
 * 历史 Bug 回归（C14）：SSH 事件 `output.dataBase64` 必须先 base64 解码
 * 再进入 `OutputThrottle` / xterm。
 *
 * 旧条件（e0917c1 引入）：`runtime.throttle.push(event.dataBase64)` 直接把
 * base64 字符串推入节流器并写入 xterm，导致用户信任主机指纹后看到乱码。
 * 本测试先复现旧条件（断言直接推 base64 会产生不可读乱码），再验证修复后
 * `decodeOutput` + 流式 UTF-8 解码路径还原真实 Shell 输出。
 */
describe("SSH 终端输出解码回归（C14）", () => {
  const shellPrompt = "\r\nWelcome to Linux\r\n[root@server ~]# ";

  it("复现旧条件：base64 字符串直接进节流器会显示乱码而非真实 Shell 输出", () => {
    const encoded = btoa(shellPrompt);
    const throttle = new OutputThrottle();
    throttle.push(encoded); // 旧实现的错误行为
    const rendered = truncateLongLine(stripDangerousSequences(throttle.takeBatch(Date.now())!).text);
    expect(rendered).not.toContain("Welcome to Linux");
    expect(rendered).not.toContain("[root@server ~]#");
    // 确实是 base64 字符（含大写/数字/等号），不是终端文本。
    expect(rendered).toMatch(/^[A-Za-z0-9+/=]+$/);
  });

  it("修复后：base64 解码 + 流式 UTF-8 解码还原真实 Shell 输出（含中文）", () => {
    const chunks = [
      "\r\nWelcome to Linux\r\n[root@server ~]# ",
      "ls -la\n",
      "总用量 24\n",
      "drwxr-xr-x 2 root root 4096 Dec 26 12:00 .\n",
    ];
    const decoder = new TextDecoder("utf-8", { fatal: false });
    const throttle = new OutputThrottle();
    let rendered = "";
    for (const chunk of chunks) {
      // 模拟后端逐块发送 UTF-8 字节的 base64；可能把多字节汉字拆到两块。
      const bytes = new TextEncoder().encode(chunk);
      const split = Math.floor(bytes.length / 2);
      for (const slice of [bytes.slice(0, split), bytes.slice(split)]) {
        const dataBase64 = btoa(String.fromCharCode(...slice));
        expect(decodeOutput(dataBase64)).toEqual(slice);
        throttle.push(decoder.decode(decodeOutput(dataBase64), { stream: true }));
      }
      let batch: string | null;
      while ((batch = throttle.takeBatch(Date.now())) !== null) {
        rendered += truncateLongLine(stripDangerousSequences(batch).text);
      }
    }
    rendered += decoder.decode();
    expect(rendered).toContain("Welcome to Linux");
    expect(rendered).toContain("[root@server ~]#");
    expect(rendered).toContain("总用量 24");
    expect(rendered).not.toMatch(/^[A-Za-z0-9+/=]+$/);
  });

  it("源码契约：output 事件先 decodeOutput 再进 throttle，不直接推 dataBase64", () => {
    const terminal = read("src/pages/terminal/terminalPage.ts");
    expect(terminal).toContain("decodeOutput(event.dataBase64)");
    expect(terminal).not.toContain("throttle.push(event.dataBase64)");
    expect(terminal).toContain("new TextDecoder(\"utf-8\"");
    expect(terminal).toContain("{ stream: true }");
  });
});
