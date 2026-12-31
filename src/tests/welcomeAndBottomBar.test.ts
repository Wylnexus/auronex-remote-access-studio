import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("C32：欢迎页参考图样式 + 底部两端纯图标缩进按钮", () => {
  const terminal = read("src/pages/terminal/terminalPage.ts");
  const main = read("src/main.ts");
  const css = read("src/styles.css");

  it("主页显示欢迎页（插画/标题/副标题/快速连接与新建连接），不显示 Shell 示例块", () => {
    expect(terminal).toContain("welcome-illustration");
    expect(terminal).toContain("欢迎使用 SSH 终端");
    expect(terminal).toContain("从左侧选择主机或新建连接开始你的会话。");
    expect(terminal).toContain('data-empty-action="quick-connect"');
    expect(terminal).toContain("快速连接");
    expect(terminal).toContain('data-empty-action="new-host"');
    expect(terminal).toContain("新建连接");
    const welcomeStart = terminal.indexOf("private emptyWelcomeHtml()");
    const welcomeEnd = terminal.indexOf("private fitActive()", welcomeStart);
    expect(terminal.slice(welcomeStart, welcomeEnd)).not.toContain("terminal-demo");
    expect(terminal).not.toContain("Auronex SSH 工作台");
    // 快速连接：优先最近连接主机，否则新建主机。
    expect(terminal).toContain("this.autoConnectHost(candidate.id)");
    expect(terminal).toContain("else this.callbacks.onRequestNewHost()");
  });

  it("底部栏两端各一个纯图标缩进按钮，中间实时状态文本", () => {
    expect(main).toContain('id="bottom-left-toggle"');
    expect(main).toContain('id="bottom-right-toggle"');
    expect(main).toContain('icon("chevronsRight", 14)');
    expect(main).toContain('icon("chevronsLeft", 14)');
    expect(main).not.toContain("<span>主机</span>");
    expect(main).not.toContain("<span>SFTP</span>");
    expect(main).toContain('id="metrics-bar-text"');
    expect(css).toContain(".metrics-bar {\n  justify-content: space-between;");
    expect(css).toContain(".metrics-bar-btn {\n  width: 26px;");
    expect(css).toContain("#metrics-bar-text {\n  flex: 1 1 auto;\n  text-align: center;");
  });
});
