//! 集中式 SSH IPC 封装：唯一允许调用 invoke/listen 的 SSH 位置
//! （PROJECT_STRUCTURE §4：services/tauri_api 封装 IPC 与类型化响应）。
//! 页面与组件不得直接使用 invoke/listen。

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export const SSH_EVENT_NAME = "ssh://event";

/** 连接认证方式（camelCase wire 契约，与后端 `ConnectAuth` 一致）。 */
export type ConnectAuth =
  | { method: "password"; password: string }
  | { method: "key_reference"; keyPath: string; passphrase?: string }
  | { method: "agent" }
  | { method: "keyboard_interactive" };

/** 主机密钥详情（未知/变更时随错误返回）。 */
export interface HostKeyDetails {
  address: string;
  port: number;
  algorithm?: string;
  fingerprint?: string;
  storedAlgorithm?: string;
  storedFingerprint?: string;
}

/** 后端错误：稳定 `code` + 简短中文消息，绝不含秘密。 */
export interface SshCommandError {
  code: string;
  message: string;
  hostKey?: HostKeyDetails;
}

/** 后端推送的连接事件（`type` 判别）。 */
export type SshEvent =
  | {
      type: "state";
      sessionId: string;
      state: "connecting" | "authenticating" | "connected" | "failed";
      reason?: string;
      message?: string;
    }
  | { type: "output"; sessionId: string; dataBase64: string }
  | {
      type: "authPrompt";
      sessionId: string;
      name: string;
      instructions: string;
      prompts: Array<{ prompt: string; echo: boolean }>;
    }
  | { type: "hostKeyUnknown"; address: string; port: number; algorithm: string; fingerprint: string }
  | {
      type: "hostKeyChanged";
      address: string;
      port: number;
      storedAlgorithm: string;
      storedFingerprint: string;
      presentedAlgorithm: string;
      presentedFingerprint: string;
    }
  | {
      type: "disconnected";
      sessionId: string;
      reason: string;
      message: string;
      keepsTerminalContent: boolean;
    };

/** 将后端错误对象规整为 `SshCommandError`（含非对象 reject 的兜底）。 */
export function normalizeError(value: unknown): SshCommandError {
  if (typeof value === "object" && value !== null) {
    const raw = value as Record<string, unknown>;
    if (typeof raw.code === "string") {
      const hostKey = raw.hostKey as HostKeyDetails | undefined;
      return {
        code: raw.code,
        message: typeof raw.message === "string" ? raw.message : "",
        hostKey,
      };
    }
  }
  return { code: "unknown", message: String(value) };
}

/** 连接主机并打开交互式 shell，返回 sessionId。 */
export async function sshConnect(args: {
  hostId: string;
  auth: ConnectAuth;
  cols: number;
  rows: number;
  colors256?: boolean;
  /** 为 true 时由后端复用本机已保存或本次运行记住的密码（auth 传占位密码即可）。 */
  useSavedPassword?: boolean;
}): Promise<string> {
  try {
    return await invoke<string>("ssh_connect", {
      hostId: args.hostId,
      auth: args.auth,
      cols: args.cols,
      rows: args.rows,
      colors256: args.colors256 ?? true,
      useSavedPassword: args.useSavedPassword ?? false,
    });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 发送键盘/粘贴输入（仅 connected 状态可用）。 */
export async function sshSendInput(sessionId: string, data: string): Promise<void> {
  try {
    await invoke("ssh_send_input", { sessionId, data });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 更新远端 PTY 行列。 */
export async function sshResize(
  sessionId: string,
  cols: number,
  rows: number,
): Promise<void> {
  try {
    await invoke("ssh_resize", { sessionId, cols, rows });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 测试连接（表单“测试连接”按钮）：完成握手+认证后立即断开，不保留会话。 */
export async function sshTestConnection(args: {
  hostId: string;
  auth: ConnectAuth;
  useSavedPassword?: boolean;
}): Promise<void> {
  try {
    await invoke("ssh_test_connection", {
      hostId: args.hostId,
      auth: args.auth,
      useSavedPassword: args.useSavedPassword ?? false,
    });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 用户主动关闭会话。 */
export async function sshDisconnect(sessionId: string): Promise<void> {
  try {
    await invoke("ssh_disconnect", { sessionId });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 回应 keyboard-interactive/MFA 提示。 */
export async function sshAuthRespond(
  sessionId: string,
  responses: string[],
): Promise<void> {
  try {
    await invoke("ssh_auth_respond", { sessionId, responses });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 确认未知主机密钥（指纹必须与实际展示的一致）。 */
export async function hostKeyTrust(args: {
  address: string;
  port: number;
  algorithm: string;
  fingerprint: string;
}): Promise<void> {
  try {
    await invoke("host_key_trust", args);
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 忘记已固定的主机密钥（变更后用户显式操作）。 */
export async function hostKeyForget(
  address: string,
  port: number,
): Promise<void> {
  try {
    await invoke("host_key_forget", { address, port });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 远端主机资源指标原始采样（字段为 null 表示远端不支持该项）。 */
export interface HostMetricsSample {
  cpuTotal: number | null;
  cpuIdle: number | null;
  memTotalKb: number | null;
  memAvailableKb: number | null;
  diskTotalKb: number | null;
  diskUsedKb: number | null;
  netRxBytes: number | null;
  netTxBytes: number | null;
  load1: number | null;
  /** 交互式 shell 的当前工作目录（无法确定时为 null）。 */
  cwd: string | null;
  /** 本次只读采样往返耗时（毫秒）。 */
  latencyMs: number;
}

/** 查询交互式 shell 当前工作目录（同一 SSH 连接的只读 exec 通道）。 */
export async function sshCurrentDir(sessionId: string): Promise<string | null> {
  try {
    return await invoke<string | null>("ssh_current_dir", { sessionId });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 采样远端主机资源指标（CPU/内存/磁盘/网络/负载/终端 cwd/延迟）。 */
export async function sshMetrics(sessionId: string): Promise<HostMetricsSample> {
  try {
    return await invoke<HostMetricsSample>("ssh_metrics", { sessionId });
  } catch (value) {
    throw normalizeError(value);
  }
}

/** 订阅连接事件；返回取消订阅函数。 */
export async function listenSshEvents(
  handler: (event: SshEvent) => void,
): Promise<UnlistenFn> {
  return listen<SshEvent>(SSH_EVENT_NAME, (event) => handler(event.payload));
}
