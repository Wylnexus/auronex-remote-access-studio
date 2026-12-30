import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("未连接回车直连 + 拖拽自动连接 SFTP 上传 + SFTP 单列表（C27）", () => {
  const terminal = read("src/pages/terminal/terminalPage.ts");
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const css = read("src/styles.css");

  it("未连接（尚未连接/已断开/连接失败）标签按回车即可连接；已连接与忙碌状态不拦截", () => {
    expect(terminal).toContain("connectOnEnterIfNotConnected");
    expect(terminal).toContain('const status = live?.status ?? "idle";');
    expect(terminal).toContain('if (status === "connected" || isBusyStatus(status)) return false;');
    expect(terminal).toContain('if (this.getHost(current.hostId)?.hasSavedPassword) {');
    expect(terminal).toContain("this.beginSavedPasswordConnect(current.hostId, current.sessionId)");
    expect(terminal).toContain("this.openConnectDialog(current.hostId, current.sessionId)");
    // 空状态与状态栏提示回车连接；断开/失败仍可按回车重连。
    expect(terminal).toContain("点击“连接会话”或直接按回车键连接");
    expect(terminal).toContain("按回车连接");
    expect(terminal).toContain("按回车重试");
    // 对话框/输入框/按钮/查找栏/已连接终端的回车不被拦截。
    expect(terminal).toContain('target.closest(".find-bar")');
    expect(terminal).toContain('target.closest("button, a, [role=\'button\']")');
  });

  it("拖拽文件到标签/终端区域或 SFTP 面板即上传到 SFTP 当前路径；未连接先自动连接", () => {
    expect(sftp).toContain("handleNativeDroppedUploadsAutoConnect");
    expect(sftp).toContain("await this.requestConnectForHost(hostId)");
    expect(sftp).toContain('if (this.store.get().rightCollapsed) this.store.setRightCollapsed(false)');
    expect(sftp).toContain("await this.handleDroppedUploads(hostId, this.stateFor(hostId), paths, targetPath)");
    expect(sftp).toContain("joinRemote(targetDir, item.name)");
    expect(sftp).toContain("void this.handleDroppedFilesAutoConnect(hostId, files, this.dropOverPanel)");
    expect(sftp).toContain("resolveDropDir");
    expect(sftp).toContain("showTopRightNotice");
    expect(sftp).toContain("displayDir");
    // 原生 drop 不再要求“已连接且右栏展开”，而是自动连接；覆盖层提示自动连接。
    expect(sftp).not.toContain("请先连接 SFTP 后再拖拽上传文件");
    expect(sftp).not.toContain("请先展开右侧 SFTP 文件栏并连接 SFTP");
    expect(sftp).toContain("释放后自动连接 SFTP 并上传到当前目录");
  });

  it("SFTP 连接后只显示一个当前路径文件列表；保留面包屑、双击进入与新增的上一级按钮", () => {
    expect(sftp).not.toContain('id="sftp-tree"');
    expect(sftp).not.toContain("renderTree");
    expect(sftp).not.toContain("toggleTreeDir");
    expect(sftp).not.toContain("openTreeFile");
    expect(sftp).toContain('class="sftp-up"');
    expect(sftp).toContain('aria-label="上一级目录"');
    expect(sftp).toContain('data-path="${escapeAttr(parent)}"');
    expect(sftp).toContain("sftp-breadcrumb");
    expect(sftp).toContain('id="sftp-files"');
    expect(sftp).toContain("data-file-name");
    expect(sftp).toContain("navigateTo(joinRemote(state.currentPath, name))");
    expect(sftp).toContain("openFileContextMenu");
    expect(sftp).toContain("sftpMkdir");
    expect(sftp).toContain("sftpRename");
    expect(sftp).toContain("sftpDelete");
    // 旧的目录树样式已移除，上一级按钮有样式。
    expect(css).not.toContain(".sftp-tree {");
    expect(css).toContain(".sftp-up {");
  });
});
