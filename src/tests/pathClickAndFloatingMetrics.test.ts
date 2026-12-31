import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { displayDir } from "../pages/sftp/sftpPage";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("C29：目录路径显示准确 + 双击进入/下载不被单击重建吞掉 + 独立浮动资源监控窗口", () => {
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const main = read("src/main.ts");
  const win = read("src/components/metricsWindow.ts");
  const css = read("src/styles.css");

  it("目录提示统一用 displayDir：根为 `/`、子目录为 `/data/`，不出现 `//`", () => {
    expect(displayDir("/")).toBe("/");
    expect(displayDir("//")).toBe("/");
    expect(displayDir("/data")).toBe("/data/");
    expect(displayDir("/data/")).toBe("/data/");
    expect(sftp).toContain("`当前目录：${displayDir(normalized)}`");
    expect(sftp).toContain("`已连接 · ${displayDir(state.currentPath)}`");
    expect(sftp).toContain("`已刷新 · ${displayDir(state.currentPath)}`");
    expect(sftp).not.toContain("当前目录：${normalized}/");
    expect(sftp).not.toContain("已连接 · ${state.currentPath}/");
    expect(sftp).toContain('export function displayDir(path: string): string');
  });

  it("单击文件行只更新选中样式，不重建 DOM；双击目录进入、双击文件下载均可用", () => {
    expect(sftp).toContain("private selectFileRow(state: HostSftpState, name: string | null): void");
    expect(sftp).toContain("row.classList.toggle(\"selected\"");
    expect(sftp).toContain('this.selectFileRow(state, fileRow.dataset.fileName ?? null)');
    expect(sftp).toContain('this.selectFileRow(state, name)');
    // 单击/右键/键盘选择路径中不得再调用 renderPanel 重建列表。
    const clickStart = sftp.indexOf('this.root.addEventListener("click"');
    const dblclickStart = sftp.indexOf('this.root.addEventListener("dblclick"');
    const clickBlock = sftp.slice(clickStart, dblclickStart);
    expect(clickBlock).not.toContain("this.renderPanel()");
    // 双击：目录进入、文件下载。
    const dblBlock = sftp.slice(dblclickStart, sftp.indexOf('this.root.addEventListener("keydown"', dblclickStart));
    expect(dblBlock).toContain("void this.navigateTo(joinRemote(state.currentPath, name))");
    expect(dblBlock).toContain("void this.downloadEntry(name)");
    // 右键菜单与工具栏仍可用。
    expect(sftp).toContain("this.openFileContextMenu");
    expect(sftp).toContain('data-sftp-action="upload"');
    expect(sftp).toContain('data-sftp-action="download"');
  });

  it("资源监控为独立悬浮窗口（方案 C），开关位于弹出后的右栏内；底部只有两个缩进按钮", () => {
    expect(win).toContain('win.id = WINDOW_ID');
    expect(win).toContain('document.body.append(win)');
    expect(win).toContain("wireDrag(win)");
    expect(win).toContain("export function toggleMetricsWindow");
    expect(win).toContain("closeMetricsWindow()");
    expect(main).toContain('id="bottom-left-toggle"');
    expect(main).toContain('id="bottom-right-toggle"');
    expect(main).not.toContain('id="metrics-window-toggle"');
    expect(sftp).toContain('data-sftp-action="metrics-window"');
    expect(sftp).toContain("toggleMetricsWindow()");
    expect(sftp).toContain('data-sftp-action="metrics-window"');
    expect(sftp).not.toContain("renderMetricsPanel");
    expect(css).toContain(".metrics-window {");
    expect(css).toContain("position: fixed;");
    expect(css).toContain(".metrics-window-head {");
  });
});
