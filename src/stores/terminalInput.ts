//! 终端输入辅助：粘贴分类确认、base64 输出解码、错误提示映射。
//! 纯逻辑、无 DOM、可单测。

import type { SshCommandError } from "../services/tauri_api/ssh";

/** 粘贴确认阈值（候选值）：超过任一阈值需用户确认。 */
export const PASTE_CONFIRM_LINES = 1;
export const PASTE_CONFIRM_CHARS = 4096;

/** 粘贴文本分类结果。 */
export type PasteDecision =
  | { kind: "paste" }
  | { kind: "confirm"; lines: number; chars: number };

/** 对要粘贴的文本分类：单行小文本直接粘贴，多行/超长需确认。 */
export function classifyPaste(text: string): PasteDecision {
  const lines = text.split("\n").length;
  const chars = text.length;
  if (lines > PASTE_CONFIRM_LINES || chars > PASTE_CONFIRM_CHARS) {
    return { kind: "confirm", lines, chars };
  }
  return { kind: "paste" };
}

/** 用户可见的确认文案（显示行数与长度）。 */
export function pasteConfirmMessage(lines: number, chars: number): string {
  return `即将粘贴 ${lines} 行 / ${chars} 字符，确认粘贴？`;
}

/** 解码后端推送的 base64 终端字节。 */
export function decodeOutput(dataBase64: string): Uint8Array {
  const binary = atob(dataBase64);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index);
  }
  return bytes;
}

/** 无修饰键的回车键判定（断开态回车重连用；不拦截 Shift/Ctrl/Alt/Meta 组合）。 */
export function isPlainEnterKey(event: {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey?: boolean;
}): boolean {
  if (event.key !== "Enter") return false;
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return false;
  return true;
}

/** 把后端错误映射为用户可见的简短状态栏提示（中文，不含秘密）。 */
export function describeInputError(error: SshCommandError): string {
  switch (error.code) {
    case "input_queue_full":
      return "输入队列已满，未发送";
    case "session_ended":
    case "session_not_found":
      return "会话已结束，请新建终端";
    default:
      return `发送失败（${error.code}）`;
  }
}

/** 把连接错误映射为用户可见提示（host key 场景由对话框处理）。 */
export function describeConnectError(error: SshCommandError): string {
  switch (error.code) {
    case "authentication_failed":
      return error.message || "认证失败";
    case "auth_blocked":
      return error.message || "尝试次数过多，请新建连接";
    case "timeout":
      return "连接超时";
    case "connect_failed":
      return "无法连接主机";
    case "key_load_failed":
      return "无法读取密钥文件（检查路径或解锁密钥）";
    case "agent_unavailable":
      return "SSH Agent 不可用或没有可用密钥";
    case "host_not_found":
      return "主机不存在";
    case "host_key_unknown":
      return "首次连接：请确认主机指纹";
    case "host_key_changed":
      return "主机密钥已变更，连接已阻断";
    case "host_key_rejected":
      return error.message || "主机密钥被拒绝";
    default:
      return error.message || `连接失败（${error.code}）`;
  }
}
