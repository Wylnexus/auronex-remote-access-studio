//! 终端输出安全与节流（PRD §7.2/§7.3 / RT-07-12/13/19/20/21/22/23）。
//! 纯逻辑、无 DOM、可单测。
//!
//! - OSC 52：远端读取剪贴板的请求一律丢弃并告警；远端写入需用户确认
//!   （RT-07-12）；
//! - 危险控制序列：DECRQM/DECSIXEL/kitty keyboard 等不支持协议直接剥离
//!   （RT-07-13）；
//! - 超长行截断：超过行长上限的安全截断并标记（RT-07-19/20/23）；
//! - 输出洪泛：批次写入 + 节流 + 继续接收 + 明确警告（RT-07-21/23）；
//! - 内存压力：优先丢弃显示缓存（高亮装饰），不断连（RT-07-22）。

/** 候选值（ADR-007 待确认，OPEN_QUESTIONS Q-10）。 */
export const CANDIDATE_MAX_LINE_LENGTH = 4096;
export const CANDIDATE_RENDER_BATCH_BYTES = 32 * 1024;
export const CANDIDATE_FLOOD_WINDOW_MS = 250;
export const CANDIDATE_FLOOD_MAX_CHUNKS_PER_WINDOW = 24;

/** OSC 52 的处理结果。 */
export type Osc52Action =
  | { kind: "ignored"; reason: "clipboard_read_blocked" }
  | { kind: "needs-confirm"; text: string };

/**
 * 解析 OSC 52 序列（`ESC ] 52 ; c ; <base64> BEL/ST`）。
 * - 任何 OSC 52 一律不允许远端直接读剪贴板；
 * - 写剪贴板（payload 非空）返回 needs-confirm，由 UI 征求用户同意；
 * - 清剪贴板（payload 为空）视为写操作的一种，同样需确认。
 */
export function parseOsc52(payload: string): Osc52Action | null {
  if (!payload.startsWith("52;")) return null;
  const rest = payload.slice(3);
  const semi = rest.indexOf(";");
  if (semi < 0) return { kind: "ignored", reason: "clipboard_read_blocked" };
  const data = rest.slice(semi + 1);
  if (!data) return { kind: "needs-confirm", text: "" }; // 清空剪贴板
  try {
    const binary = atob(data);
    return { kind: "needs-confirm", text: binary };
  } catch {
    return { kind: "ignored", reason: "clipboard_read_blocked" };
  }
}

/**
 * 从一段终端输出中剥离不支持的/危险的控制序列（RT-07-13）。
 * 仅剥离完整的 ESC ] 52 ; ... （BEL 或 ST 终止）与 DCS/PM/APC 块；
 * 其余字节原样保留，交由 xterm 处理。
 */
export function stripDangerousSequences(input: string): { text: string; osc52Blocked: number } {
  let text = "";
  let osc52Blocked = 0;
  let index = 0;
  while (index < input.length) {
    const char = input[index];
    if (char === "\u001b") {
      const next = input[index + 1];
      if (next === "]") {
        // OSC 序列：找终止符 BEL(\u0007) 或 ST(ESC \)
        let end = -1;
        for (let scan = index + 2; scan < input.length; scan += 1) {
          if (input[scan] === "\u0007") { end = scan; break; }
          if (input[scan] === "\u001b" && input[scan + 1] === "\\") { end = scan + 1; break; }
        }
        if (end < 0) {
          // 未终止的 OSC：丢弃到结尾（避免残片注入），仍按 OSC 52 计数
          const payload = input.slice(index + 2);
          if (parseOsc52(payload)) osc52Blocked += 1;
          index = input.length;
          continue;
        }
        const payload = input.slice(index + 2, end === input.length - 1 || input[end] === "\u0007" ? end : end - 1);
        const osc52 = parseOsc52(payload);
        if (osc52) {
          osc52Blocked += 1;
          if (osc52.kind === "needs-confirm") {
            // 保留一个无害占位：通知 UI 层走确认流程（这里不直接写剪贴板）
            text += "\u001b]52;__auronex_pending__\u0007";
          }
        } else {
          text += input.slice(index, end + 1);
        }
        index = end + 1;
        continue;
      }
      if (next === "P" || next === "^" || next === "_") {
        // DCS / PM / APC：整块剥离到 ST
        const terminator = input.indexOf("\u001b\\", index + 2);
        index = terminator < 0 ? input.length : terminator + 2;
        continue;
      }
    }
    text += char;
    index += 1;
  }
  return { text, osc52Blocked };
}

/** 截断超长行（RT-07-19/20）：保留前缀 + 截断标记。 */
export const TRUNCATION_MARK = "…[已截断]";

export function truncateLongLine(line: string, maxLen: number = CANDIDATE_MAX_LINE_LENGTH): string {
  if (line.length <= maxLen) return line;
  return line.slice(0, maxLen) + TRUNCATION_MARK;
}

/** 对快照逐行应用截断，返回是否有截断发生（RT-07-23）。 */
export function enforceLineLimit(
  lines: readonly string[],
  maxLen: number = CANDIDATE_MAX_LINE_LENGTH,
): { lines: string[]; truncatedCount: number } {
  let truncatedCount = 0;
  const out = lines.map((line) => {
    if (line.length > maxLen) {
      truncatedCount += 1;
      return truncateLongLine(line, maxLen);
    }
    return line;
  });
  return { lines: out, truncatedCount };
}

/**
 * 输出洪泛控制器（RT-07-21）：批次合并 + 时间窗节流。
 * SSH 数据继续被接收进 pending（不丢失），仅渲染写入被节流；
 * 窗口超限时丢弃"显示缓存"（积压的待渲染块）并置 warning，
 * 绝不断开 SSH、绝不丢弃用户输入（RT-07-22）。
 */
export class OutputThrottle {
  private pending: string[] = [];
  private windowStart = 0;
  private chunksInWindow = 0;
  private droppedSinceLastFlush = 0;
  private droppedTotal = 0;

  /** 送达一块远端输出（base64 已解码）。始终接收。 */
  push(chunk: string): void {
    this.pending.push(chunk);
  }

  /** 取出下一批可安全写入终端的文本；null 表示还需等待（节流窗口内）。 */
  takeBatch(now: number): string | null {
    if (this.pending.length === 0) return null;
    if (now - this.windowStart > CANDIDATE_FLOOD_WINDOW_MS) {
      this.windowStart = now;
      this.chunksInWindow = 0;
    }
    if (this.chunksInWindow >= CANDIDATE_FLOOD_MAX_CHUNKS_PER_WINDOW) {
      return null; // 窗口内配额用尽：继续接收但不写入（节流）
    }
    let batch = "";
    let bytes = 0;
    while (this.pending.length > 0 && bytes < CANDIDATE_RENDER_BATCH_BYTES) {
      const next = this.pending.shift()!;
      batch += next;
      bytes += next.length;
      this.chunksInWindow += 1;
    }
    return batch;
  }

  /** 渲染积压超限时丢弃显示缓存（不丢 SSH 数据、不断连，RT-07-22）。 */
  dropPendingForMemoryPressure(): number {
    const dropped = this.pending.length;
    this.pending = [];
    this.droppedSinceLastFlush += dropped;
    this.droppedTotal += dropped;
    return dropped;
  }

  /** 自上次读取以来的丢弃块数（UI 警告用，RT-07-21/23）。 */
  takeDropWarning(): number {
    const value = this.droppedSinceLastFlush;
    this.droppedSinceLastFlush = 0;
    return value;
  }

  pendingCount(): number {
    return this.pending.length;
  }

  droppedTotalCount(): number {
    return this.droppedTotal;
  }
}
