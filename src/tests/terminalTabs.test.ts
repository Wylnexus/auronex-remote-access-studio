import { describe, expect, it, beforeEach } from "vitest";
import {
  addTerminalTab,
  cleanRemoteTitle,
  closeHostTab,
  closeTerminalTab,
  findTab,
  markDisconnected,
  openHostTab,
  reorderTerminalTabs,
  resetLocalTabIdsForTest,
  setTabStatus,
  setTabTitle,
  type HostTab,
} from "../stores/terminalTabs";

function sample(): HostTab[] {
  return openHostTab([], "h-1", "Box A");
}

describe("终端标签模型", () => {
  beforeEach(() => resetLocalTabIdsForTest());

  it("打开主机标签会创建主机标签与第一个子标签", () => {
    const hosts = sample();
    expect(hosts).toHaveLength(1);
    expect(hosts[0].id).toBe("h-1");
    expect(hosts[0].terminals).toHaveLength(1);
    expect(hosts[0].terminals[0].status).toBe("connecting");
    expect(hosts[0].terminals[0].sessionId).toBeNull();
  });

  it("重复打开同一主机是幂等的", () => {
    const once = sample();
    const twice = openHostTab(once, "h-1", "Box A");
    expect(twice).toBe(once);
    expect(twice[0].terminals).toHaveLength(1);
  });

  it("同主机重复连接新增独立子标签", () => {
    let hosts = sample();
    hosts = setTabStatus(hosts, hosts[0].terminals[0].id, "connected", "sess-1");
    hosts = addTerminalTab(hosts, "h-1", "Box A");
    expect(hosts[0].terminals).toHaveLength(2);
    expect(hosts[0].terminals[1].sessionId).toBeNull();
    expect(hosts[0].terminals[1].status).toBe("connecting");
  });

  it("关闭活动子标签需要确认（返回 null）", () => {
    const hosts = sample();
    const tabId = hosts[0].terminals[0].id;
    expect(closeTerminalTab(hosts, tabId, false)).toBeNull();
  });

  it("确认后关闭唯一子标签会同时关闭主机标签", () => {
    const hosts = sample();
    const tabId = hosts[0].terminals[0].id;
    const closed = closeTerminalTab(hosts, tabId, true)!;
    expect(closed).toHaveLength(0);
  });

  it("确认后关闭多子标签之一保留主机标签与其余子标签", () => {
    let hosts = sample();
    hosts = addTerminalTab(hosts, "h-1", "Box A");
    const first = hosts[0].terminals[0].id;
    const closed = closeTerminalTab(hosts, first, true)!;
    expect(closed).toHaveLength(1);
    expect(closed[0].terminals).toHaveLength(1);
    expect(closed[0].terminals[0].id).not.toBe(first);
  });

  it("关闭最后主机标签后列表为空（回到主页）", () => {
    const hosts = sample();
    const tabId = hosts[0].terminals[0].id;
    expect(closeTerminalTab(hosts, tabId, true)).toHaveLength(0);
    expect(closeHostTab(openHostTab([], "h-9", "X"), "h-9", true)).toHaveLength(0);
  });

  it("关闭主机标签也需要确认", () => {
    const hosts = sample();
    expect(closeHostTab(hosts, "h-1", false)).toBeNull();
  });

  it("断连后为终态且不自动重连（状态不被回退）", () => {
    let hosts = sample();
    const tabId = hosts[0].terminals[0].id;
    hosts = setTabStatus(hosts, tabId, "connected", "sess-9");
    hosts = markDisconnected(hosts, tabId, "connection_lost", "connection lost");
    const tab = findTab(hosts, tabId)!.tab;
    expect(tab.status).toBe("disconnected");
    expect(tab.reason).toBe("connection_lost");
    expect(tab.sessionId).toBe("sess-9");
    // 终态守卫：任何状态镜像更新（含后端事件乱序送达）都不能把
    // disconnected 改回其他状态；重连只能显式新建子标签。
    hosts = setTabStatus(hosts, tabId, "connected", "sess-9");
    hosts = setTabStatus(hosts, tabId, "connecting");
    hosts = setTabStatus(hosts, tabId, "authenticating", "sess-10");
    const guarded = findTab(hosts, tabId)!.tab;
    expect(guarded.status).toBe("disconnected");
    expect(guarded.reason).toBe("connection_lost");
    expect(guarded.sessionId).toBe("sess-9");
  });

  it("failed 同样是终态，不可回退", () => {
    let hosts = sample();
    const tabId = hosts[0].terminals[0].id;
    hosts = setTabStatus(hosts, tabId, "failed");
    expect(findTab(hosts, tabId)!.tab.status).toBe("failed");
    hosts = setTabStatus(hosts, tabId, "connected", "sess-x");
    expect(findTab(hosts, tabId)!.tab.status).toBe("failed");
    expect(findTab(hosts, tabId)!.tab.sessionId).toBeNull();
  });

  it("非终态时状态镜像正常更新", () => {
    let hosts = sample();
    const tabId = hosts[0].terminals[0].id;
    hosts = setTabStatus(hosts, tabId, "authenticating");
    expect(findTab(hosts, tabId)!.tab.status).toBe("authenticating");
    hosts = setTabStatus(hosts, tabId, "connected", "sess-1");
    const tab = findTab(hosts, tabId)!.tab;
    expect(tab.status).toBe("connected");
    expect(tab.sessionId).toBe("sess-1");
    // 连接成功后 sessionId 不被无参更新抹掉。
    hosts = setTabStatus(hosts, tabId, "connected");
    expect(findTab(hosts, tabId)!.tab.sessionId).toBe("sess-1");
  });

  it("显式新建子标签是唯一重连途径", () => {
    let hosts = sample();
    const tabId = hosts[0].terminals[0].id;
    hosts = setTabStatus(hosts, tabId, "connected", "sess-9");
    hosts = markDisconnected(hosts, tabId, "connection_lost", "connection lost");
    hosts = addTerminalTab(hosts, "h-1", "Box A");
    expect(hosts[0].terminals[1].status).toBe("connecting");
    expect(hosts[0].terminals[1].id).not.toBe(tabId);
    expect(findTab(hosts, tabId)!.tab.status).toBe("disconnected");
  });

  it("子标签重排在同主机内生效且跨主机被忽略", () => {
    let hosts = sample();
    hosts = addTerminalTab(hosts, "h-1", "Box A");
    hosts = addTerminalTab(hosts, "h-1", "Box A");
    const reordered = reorderTerminalTabs(hosts, "h-1", 0, 2);
    expect(reordered[0].terminals[0].id).toBe(hosts[0].terminals[1].id);
    expect(reordered[0].terminals[2].id).toBe(hosts[0].terminals[0].id);
    // 越界/同位不改变顺序
    expect(reorderTerminalTabs(hosts, "h-1", 0, 0)[0].terminals).toEqual(
      hosts[0].terminals,
    );
    expect(reorderTerminalTabs(hosts, "h-1", -1, 2)[0].terminals).toEqual(
      hosts[0].terminals,
    );
  });

  it("远端标题清洗控制字符并限长 64", () => {
    expect(cleanRemoteTitle("user@host: ~")).toBe("user@host: ~");
    expect(cleanRemoteTitle("a\u001b]0;x\u0007b")).toBe("ab");
    expect(cleanRemoteTitle("x".repeat(100))).toHaveLength(64);
    expect(cleanRemoteTitle("\u0007")).toBe("");
    // 全角/中文保留
    expect(cleanRemoteTitle("服务器 /var/log")).toBe("服务器 /var/log");
  });

  it("空清洗结果不改标题", () => {
    let hosts = sample();
    const tabId = hosts[0].terminals[0].id;
    hosts = setTabTitle(hosts, tabId, "\u0007");
    expect(findTab(hosts, tabId)!.tab.title).toBe("Box A");
  });

  it("findTab 找不到时返回 null", () => {
    expect(findTab(sample(), "missing")).toBeNull();
  });
});
