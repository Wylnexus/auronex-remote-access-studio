import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("C30：左右导航栏收起无残留、由底部两个按钮弹出、工具图标在对应导航栏内", () => {
  const main = read("src/main.ts");
  const hostSidebar = read("src/pages/hosts/hostSidebar.ts");
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const css = read("src/styles.css");

  it("底部栏只有两个缩进按钮 + 实时状态文本，不再有资源监控按钮", () => {
    expect(main).toContain('id="bottom-left-toggle"');
    expect(main).toContain('id="bottom-right-toggle"');
    expect(main).toContain('id="metrics-bar-text"');
    expect(main).not.toContain('id="metrics-window-toggle"');
    expect(main).toContain("store?.setLeftCollapsed(!current)");
    expect(main).toContain("store?.setRightCollapsed(!current)");
    expect(css).toContain(".metrics-bar-toggles {");
  });

  it("C35：启动时左右导航栏都展开，且不恢复上次打开的主机标签", () => {
    expect(main).toContain("store.resetOpenWorkspaces()");
    expect(main).toContain("store.setLeftCollapsed(false)");
    expect(main).toContain("store.setRightCollapsed(false)");
    expect(main).toContain('leftRoot.classList.remove("collapsed")');
    expect(main).toContain('rightRoot.classList.remove("collapsed")');
    expect(main).toContain("store.subscribe(syncBottomToggles)");
    expect(css).toContain("z-index: 100;");
    expect(css).not.toContain("width: 52px;");
    expect(css).not.toContain("width: 46px;");
  });

  it("折叠后左右栏完全隐藏，不再渲染任何窄图标栏（无红框）", () => {
    expect(hostSidebar).not.toContain("renderRail");
    expect(hostSidebar).not.toContain('id="left-expand"');
    expect(sftp).not.toContain("renderRail");
    expect(sftp).not.toContain('class="sftp-rail"');
    expect(css).toMatch(/\.sidebar-left\.collapsed,\s*\.sidebar-right\.collapsed\s*\{[^}]*display:\s*none/s);
    expect(css).toMatch(/\.sidebar-left\.collapsed,\s*\.sidebar-right\.collapsed\s*\{[^}]*width:\s*0/s);
    // C35：展开态是正常占位列（不再覆盖主终端），折叠态完全隐藏
    expect(css).not.toContain(".sidebar-left:not(.collapsed),\n.sidebar-right:not(.collapsed) {");
  });

  it("弹出后的导航栏内含工具图标：左栏品牌/新建/设置，右栏终端工具栏与资源监控入口", () => {
    expect(hostSidebar).toContain('id="left-collapse"');
    expect(hostSidebar).toContain('id="new-host"');
    expect(hostSidebar).toContain('id="open-settings"');
    expect(hostSidebar).toContain('id="host-search"');
    expect(sftp).toContain('id="right-term-tools"');
    expect(sftp).toContain('data-sftp-action="metrics-window"');
    expect(sftp).toContain("toggleMetricsWindow()");
    expect(sftp).toContain('data-sftp-action="collapse"');
    expect(sftp).toContain('data-sftp-action="upload"');
    expect(sftp).toContain('data-sftp-action="download"');
    expect(sftp).toContain('data-sftp-action="refresh"');
  });
});
