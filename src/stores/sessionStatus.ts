//! 会话实时状态（前端展示用；权威来源为后端事件）。
//! 与持久化的工作区状态分离：重启后所有会话回到 `idle`（需重新认证连接）。

export type SessionLiveStatus =
  | "idle"
  | "connecting"
  | "authenticating"
  | "connected"
  | "failed"
  | "disconnected";

export function isBusyStatus(status: SessionLiveStatus): boolean {
  return status === "connecting" || status === "authenticating";
}

export function statusLabel(status: SessionLiveStatus): string {
  switch (status) {
    case "connected":
      return "已连接";
    case "connecting":
      return "正在连接…";
    case "authenticating":
      return "正在认证…";
    case "failed":
      return "连接失败";
    case "disconnected":
      return "已断开";
    default:
      return "未连接";
  }
}

/** 聚合一台主机下多个会话的展示状态（用于左侧主机节点状态点）。 */
export function aggregateHostStatus(
  statuses: readonly SessionLiveStatus[],
): SessionLiveStatus {
  if (statuses.includes("connected")) return "connected";
  if (statuses.some((status) => isBusyStatus(status))) return "connecting";
  if (statuses.includes("failed")) return "failed";
  if (statuses.includes("disconnected")) return "disconnected";
  return "idle";
}
