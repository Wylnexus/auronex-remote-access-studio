//! 终端复制策略（PRD §9 / RT-09-01、RT-09-02、RT-09-03）。
//!
//! - 仅复制明确选中的文本：没有选择（空串/undefined）返回 `none`，调用方不得复制全屏；
//! - 原文原样保留：不 trim、不合并空白/空行、不替换制表符，换行与首尾空白全部保留；
//! - 大选择确认：字符数或行数超过阈值时先确认；阈值是候选值（Q 待确认），
//!   仅影响“是否需要确认”，不改变复制内容。
//!
//! 纯逻辑、无 DOM、可单测。

/** 需要确认的字符数阈值（候选）：`selection.length > 10_000` 时确认。 */
export const COPY_CONFIRM_CHARS = 10_000;

/** 需要确认的行数阈值（候选）：`selection.split("\n").length > 200` 时确认。 */
export const COPY_CONFIRM_LINES = 200;

/** 复制决策：none = 无选择；copy = 直接原样复制；confirm = 先确认再原样复制。 */
export type CopyDecision =
  | { kind: "none" }
  | { kind: "copy"; text: string }
  | { kind: "confirm"; text: string; chars: number; lines: number };

/**
 * 对终端选区分类。
 *
 * - `""` / `null` / `undefined` → `none`（不复制、不访问剪贴板）；
 * - 其它（包括纯空白 `"   "`、纯换行）都是有效选择 → 原样返回；
 * - `chars = selection.length`（UTF-16 码元数，与 JS 字符串长度一致）；
 *   `lines = selection.split("\n").length`（末尾换行会多计一行，与编辑器行号一致）；
 * - 任一指标严格大于阈值 → `confirm`，等于阈值不确认。
 */
export function classifyCopy(selection: string | null | undefined): CopyDecision {
  if (selection === null || selection === undefined || selection === "") {
    return { kind: "none" };
  }
  const text = selection;
  const chars = text.length;
  const lines = text.split("\n").length;
  if (chars > COPY_CONFIRM_CHARS || lines > COPY_CONFIRM_LINES) {
    return { kind: "confirm", text, chars, lines };
  }
  return { kind: "copy", text };
}

/** 大选择复制确认文案（含行数与字符数，中文）。 */
export function copyConfirmMessage(chars: number, lines: number): string {
  return `所选内容较大（${chars} 字符 / ${lines} 行），确认复制到剪贴板？`;
}
