import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("按 IP 节点广播与拖拽上传（C16）", () => {
  const terminal = read("src/pages/terminal/terminalPage.ts");
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const css = read("src/styles.css");

  it("广播输入按 IP 节点选择目标：当前 IP / 全部 IP / 关闭，只发给已连接会话", () => {
    expect(terminal).toContain('broadcastTarget: { hostId: string } | null = null');
    expect(terminal).toContain("handleBroadcastTool(anchor)");
    expect(terminal).toContain("当前 IP：");
    expect(terminal).toContain("全部 IP 节点");
    expect(terminal).toContain("关闭广播");
    expect(terminal).toContain("candidateHostId !== target");
    expect(terminal).toContain('live?.status === "connected" && live.sessionId');
    expect(terminal).toContain("广播已开启：按 IP");
    expect(terminal).toContain("广播中 · 全部 IP");
    expect(terminal).toContain("broadcastLabel(connectedCount)");
    // 不应再按单一 activeHostId 固定广播。
    expect(terminal).not.toContain("this.broadcast = !this.broadcast");
  });

  it("拖拽上传不再因坐标命中问题失效：原生 drop 事件即可上传，提示覆盖全窗口", () => {
    expect(sftp).toContain("listenFileDrops");
    expect(sftp).toContain("handleFileDropEvent");
    expect(sftp).not.toContain("!this.isPointOverPanel(event.x, event.y)");
    // C27：拖拽不再要求 SFTP 已连接/右栏已展开；未连接时先自动连接再上传到当前路径。
    expect(sftp).toContain("void this.handleNativeDroppedUploadsAutoConnect(hostId, paths, this.dropOverPanel)");
    expect(sftp).toContain("await this.requestConnectForHost(hostId)");
    expect(sftp).toContain("未检测到可上传的本地文件（若从浏览器拖入，请改用 Finder 文件）");
    expect(sftp).toContain("await this.handleDroppedUploads(hostId, this.stateFor(hostId), paths, targetPath)");
    expect(css).toContain("position: fixed;\n  inset: 8px;");
    expect(css).toContain("z-index: 120;");
  });
});
