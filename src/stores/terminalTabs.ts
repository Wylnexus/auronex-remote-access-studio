//! 终端标签展示状态（PROJECT_STRUCTURE §4：stores 仅维护前端展示状态，
//! 后端是连接状态的权威来源）。纯逻辑、无 DOM、可单测。
//!
//! 结构规则（PRD §7.1）：
//! - 顶层为主机标签，主机内为终端子标签（RT-07-01）；
//! - 每个子标签独立 session（RT-06-10），断连即终态、绝不自动重连
//!   （RT-06-07）；
//! - 关闭最后一个主机标签回到主机列表，应用不退出（RT-07-03）。

/** 子标签的连接状态镜像（权威来源在后端）。 */
export type TerminalTabStatus =
  | "connecting"
  | "authenticating"
  | "connected"
  | "failed"
  | "disconnected";

export interface TerminalTab {
  /** 子标签 id（= 后端 sessionId；连接成功前为本地临时 id）。 */
  id: string;
  hostId: string;
  title: string;
  status: TerminalTabStatus;
  /** 后端给出的断开原因消息（断连后展示，内容保留）。 */
  message: string;
  /** 断开原因代码，如 `user_initiated` / `connection_lost`。 */
  reason: string;
  /** 该子标签曾连上的会话 id；断开后保留供显示，不再自动重连。 */
  sessionId: string | null;
}

export interface HostTab {
  id: string;
  name: string;
  terminals: TerminalTab[];
}

/** 清洗远端标题：剥掉控制字符与 OSC 残留，限长 64（RT-07-05）。 */
export function cleanRemoteTitle(raw: string, maxLen = 64): string {
  // 先整段剥除 OSC 序列（ESC ] ... BEL / ESC \），防止其中的可打印
  // 残留（如 `]0;`）混入标题。
  let text = raw.replace(/\u001b\][^\u0007\u001b]*(?:\u0007|\u001b\\)/g, "");
  // 删除剩余 C0/C1 控制字符与 DEL，保留可打印字符（含空格）。
  text = text.replace(/[\u0000-\u001f\u007f-\u009f]/g, "");
  // 控制符删除后可能余下 `]0;` 形式的参数前缀，一并剥掉。
  text = text.replace(/\]?[01]\d;/g, "");
  return text.length > maxLen ? text.slice(0, maxLen) : text;
}

let nextLocalId = 1;
/** 生成连接成功前的本地临时子标签 id。 */
export function newLocalTabId(): string {
  const id = `local-${nextLocalId}`;
  nextLocalId += 1;
  return id;
}

/** 重置本地 id 计数（仅测试用）。 */
export function resetLocalTabIdsForTest(): void {
  nextLocalId = 1;
}

/** 打开某主机的第一个终端标签；已存在则返回原状态（幂等）。 */
export function openHostTab(
  hosts: HostTab[],
  hostId: string,
  hostName: string,
): HostTab[] {
  if (hosts.some((host) => host.id === hostId)) return hosts;
  const tab: TerminalTab = {
    id: newLocalTabId(),
    hostId,
    title: hostName,
    status: "connecting",
    message: "",
    reason: "",
    sessionId: null,
  };
  return [...hosts, { id: hostId, name: hostName, terminals: [tab] }];
}

/** 在主机下新增子标签（复制终端/重连 = 全新独立会话，RT-06-10）。 */
export function addTerminalTab(
  hosts: HostTab[],
  hostId: string,
  title: string,
): HostTab[] {
  return hosts.map((host) =>
    host.id === hostId
      ? {
          ...host,
          terminals: [
            ...host.terminals,
            {
              id: newLocalTabId(),
              hostId,
              title,
              status: "connecting" as const,
              message: "",
              reason: "",
              sessionId: null,
            },
          ],
        }
      : host,
  );
}

/**
 * 关闭子标签。返回 null 表示需要用户确认；`confirmed: true` 时执行关闭，
 * 关闭主机最后一个子标签时同时移除该主机标签。
 */
export function closeTerminalTab(
  hosts: HostTab[],
  tabId: string,
  confirmed: boolean,
): HostTab[] | null {
  const owner = hosts.find((host) =>
    host.terminals.some((tab) => tab.id === tabId),
  );
  if (!owner) return hosts;
  if (!confirmed) return null; // 需要确认（RT-07-03）
  const remaining = owner.terminals.filter((tab) => tab.id !== tabId);
  if (remaining.length === 0) {
    return hosts.filter((host) => host.id !== owner.id);
  }
  return hosts.map((host) =>
    host.id === owner.id ? { ...host, terminals: remaining } : host,
  );
}

/** 关闭主机标签（关闭其全部子标签）。`confirmed` 同上。 */
export function closeHostTab(
  hosts: HostTab[],
  hostId: string,
  confirmed: boolean,
): HostTab[] | null {
  if (!hosts.some((host) => host.id === hostId)) return hosts;
  if (!confirmed) return null;
  return hosts.filter((host) => host.id !== hostId);
}

/** 同主机内子标签重排（RT-07-02）；跨主机拖动被忽略。 */
export function reorderTerminalTabs(
  hosts: HostTab[],
  hostId: string,
  fromIndex: number,
  toIndex: number,
): HostTab[] {
  return hosts.map((host) => {
    if (host.id !== hostId) return host;
    const terminals = [...host.terminals];
    if (
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= terminals.length ||
      toIndex >= terminals.length ||
      fromIndex === toIndex
    ) {
      return host;
    }
    const [moved] = terminals.splice(fromIndex, 1);
    terminals.splice(toIndex, 0, moved);
    return { ...host, terminals };
  });
}

/**
 * 更新子标签状态（后端 state 事件镜像）。
 *
 * `disconnected` 是终态：一旦断开，任何状态镜像更新（包括后端事件的
 * 乱序送达）都不能把它改回 connecting/authenticating/connected——重连
 * 只能通过用户显式新建子标签（全新 session）实现（RT-06-07）。`failed`
 * 同样不可回退。
 */
export function setTabStatus(
  hosts: HostTab[],
  tabId: string,
  status: TerminalTabStatus,
  sessionId?: string,
): HostTab[] {
  return hosts.map((host) => ({
    ...host,
    terminals: host.terminals.map((tab) =>
      tab.id === tabId && tab.status !== "disconnected" && tab.status !== "failed"
        ? { ...tab, status, sessionId: sessionId ?? tab.sessionId }
        : tab,
    ),
  }));
}

/** 断开：终态 + 原因 + 内容保留标记；不自动重连（RT-06-07）。 */
export function markDisconnected(
  hosts: HostTab[],
  tabId: string,
  reason: string,
  message: string,
): HostTab[] {
  return hosts.map((host) => ({
    ...host,
    terminals: host.terminals.map((tab) =>
      tab.id === tabId
        ? { ...tab, status: "disconnected" as const, reason, message }
        : tab,
    ),
  }));
}

/** 更新远端标题：只改对应子标签（RT-07-05），不影响应用标题。 */
export function setTabTitle(
  hosts: HostTab[],
  tabId: string,
  title: string,
): HostTab[] {
  const clean = cleanRemoteTitle(title);
  if (!clean) return hosts;
  return hosts.map((host) => ({
    ...host,
    terminals: host.terminals.map((tab) =>
      tab.id === tabId ? { ...tab, title: clean } : tab,
    ),
  }));
}

/** 按子标签 id 查找所属主机标签与子标签。 */
export function findTab(
  hosts: HostTab[],
  tabId: string,
): { host: HostTab; tab: TerminalTab } | null {
  for (const host of hosts) {
    const tab = host.terminals.find((candidate) => candidate.id === tabId);
    if (tab) return { host, tab };
  }
  return null;
}
