import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { closeHostWorkspace, defaultWorkspace, removeHostSession } from "../stores/workspace";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("双击 IP 自动 SSH 连接与删除最后一个子标签后关闭工作区（C18）", () => {
  const sidebar = read("src/pages/hosts/hostSidebar.ts");
  const main = read("src/main.ts");
  const terminal = read("src/pages/terminal/terminalPage.ts");

  it("左侧 IP 节点用自建双击判定（DOM 重建不丢 dblclick）并触发 onConnectHost", () => {
    expect(sidebar).toContain("onConnectHost: (hostId: string) => void");
    expect(sidebar).toContain("detectHostDoubleClick(hostId)");
    expect(sidebar).toContain("now - this.lastHostClick.at <= 400");
    expect(sidebar).toContain('case "host-open":');
    expect(sidebar).toContain("this.callbacks.onConnectHost(hostId)");
    expect(sidebar).toContain('data-host-id="${escapeAttr(host.id)}" title="双击自动 SSH 连接');
    expect(main).toContain("onConnectHost: (hostId) => {");
    expect(main).toContain("terminal?.autoConnectHost(hostId);");
  });

  it("autoConnectHost 确保标签1存在并在已保存/本次运行已记住密码时自动连接", () => {
    expect(terminal).toContain("autoConnectHost(");
    expect(terminal).toContain(
      "const session = sessions[0] ?? this.store.addSession(hostId, nextSessionName(sessions));",
    );
    expect(terminal).toContain("this.beginSavedPasswordConnect(hostId, session.id)");
    expect(terminal).toContain("this.openConnectDialog(hostId, session.id)");
  });

  it("删除最后一个子标签后关闭主机工作区（行为核对）", () => {
    expect(terminal).toContain("this.store.removeSession(hostId, sessionId);");
    expect(terminal).toContain("sessionsByHost[hostId] ?? []).length === 0");
    expect(terminal).toContain("this.store.closeHost(hostId);");
    // 纯函数核对：删除最后一个会话后关闭工作区，activeHostId 切到其他主机或 null。
    let state = defaultWorkspace();
    state = { ...state, openHosts: ["h-1"], activeHostId: "h-1" };
    state = { ...state, sessionsByHost: { "h-1": [{ id: "s-1", name: "标签1" }] } };
    state = { ...state, activeSessionByHost: { "h-1": "s-1" } };
    const afterRemove = removeHostSession(state, "h-1", "s-1");
    expect(afterRemove.sessionsByHost["h-1"]).toBeUndefined();
    expect(afterRemove.openHosts).toEqual(["h-1"]); // 未关闭前仍残留
    const afterClose = closeHostWorkspace(afterRemove, "h-1");
    expect(afterClose.openHosts).toEqual([]);
    expect(afterClose.activeHostId).toBeNull();
  });
});
