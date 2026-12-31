import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  addHostSession,
  defaultWorkspace,
  openHost,
  resetOpenWorkspaces,
  setLeftCollapsed,
  setRightCollapsed,
} from "../stores/workspace";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("C35：启动不显示服务器 IP 标签、两侧导航栏默认展开、连接后自动收起", () => {
  it("resetOpenWorkspaces 清空已打开主机标签/当前主机/活动会话，保留会话定义与折叠状态", () => {
    let state = defaultWorkspace();
    state = addHostSession(state, "h-1", "标签1").state;
    state = openHost(state, "h-1");
    state = setLeftCollapsed(state, false);
    state = setRightCollapsed(state, false);
    expect(state.openHosts).toEqual(["h-1"]);
    expect(state.activeHostId).toBe("h-1");
    expect(Object.keys(state.activeSessionByHost)).toEqual(["h-1"]);

    const reset = resetOpenWorkspaces(state);
    expect(reset.openHosts).toEqual([]);
    expect(reset.activeHostId).toBeNull();
    expect(reset.activeSessionByHost).toEqual({});
    // 主机会话定义保留，重新打开主机时仍可恢复
    expect(reset.sessionsByHost["h-1"]?.length).toBe(1);
    expect(reset.leftCollapsed).toBe(false);
    expect(reset.rightCollapsed).toBe(false);
    // 幂等：已经是空工作区时返回原对象
    expect(resetOpenWorkspaces(reset)).toBe(reset);
  });

  it("main 启动时清空上次标签并展开左右栏，连接发起时仍自动收起", () => {
    const main = read("src/main.ts");
    expect(main).toContain("store.resetOpenWorkspaces();");
    expect(main).toContain("store.setLeftCollapsed(false);");
    expect(main).toContain("store.setRightCollapsed(false);");
    expect(main).toContain('leftRoot.classList.remove("collapsed")');
    expect(main).toContain('rightRoot.classList.remove("collapsed")');
    expect(main).toContain("store?.setLeftCollapsed(true)");
    expect(main).toContain("store?.setRightCollapsed(true)");
  });

  it("WorkspaceStore 提供 resetOpenWorkspaces 并持久化清空结果", () => {
    const storeSource = read("src/stores/workspaceStore.ts");
    expect(storeSource).toContain("resetOpenWorkspaces(): void {");
    expect(storeSource).toContain("this.commit(resetOpenWorkspacesState(this.state));");
  });

  it("展开态为正常占位列（非 fixed 覆盖），折叠态完全隐藏", () => {
    const css = read("src/styles.css");
    expect(css).not.toContain(".sidebar-left:not(.collapsed),\n.sidebar-right:not(.collapsed) {");
    expect(css).not.toMatch(/\.sidebar-left:not\(\.collapsed\)\s*\{[^}]*position:\s*fixed/s);
    expect(css).toMatch(/\.sidebar-left\.collapsed,\s*\.sidebar-right\.collapsed\s*\{[^}]*display:\s*none/s);
    expect(css).toContain(".sidebar-left {\n  width: 232px;\n  flex: 0 0 232px;");
  });
});
