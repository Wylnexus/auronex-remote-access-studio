import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("C33：参考 sshyard，发起连接即自动回收左右导航栏（终端优先）", () => {
  const main = read("src/main.ts");
  const terminal = read("src/pages/terminal/terminalPage.ts");

  it("终端在弹连接框与直接连接两个入口都通知主控制器", () => {
    expect(terminal).toContain("onConnectStarted?: () => void;");
    expect(terminal).toContain("this.callbacks.onConnectStarted?.();");
    expect(terminal.split("this.callbacks.onConnectStarted?.();").length - 1).toBeGreaterThanOrEqual(2);
  });

  it("主控制器在 onConnectStarted 中同时收起左右栏", () => {
    expect(main).toContain("onConnectStarted: () => {");
    expect(main).toContain("store?.setLeftCollapsed(true)");
    expect(main).toContain("store?.setRightCollapsed(true)");
    expect(main).toContain("store.setLeftCollapsed(true)");
    expect(main).toContain("store.setRightCollapsed(true)");
  });

  it("双击主机/新建自动连接/欢迎页快速连接/回车重连均汇聚到终端连接入口", () => {
    const sidebar = read("src/pages/hosts/hostSidebar.ts");
    expect(sidebar).toContain("this.callbacks.onConnectHost(hostId)");
    expect(main).toContain("terminal?.autoConnectHost(hostId, credentials)");
    expect(main).toContain("terminal?.autoConnectHost(hostId)");
    expect(terminal).toContain("this.autoConnectHost(candidate.id)");
    expect(terminal).toContain("connectOnEnterIfNotConnected");
  });
});
