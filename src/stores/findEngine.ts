//! 终端查找引擎（PRD §8 / RT-08-01~07、17~22）。纯逻辑、无 DOM、可单测。
//!
//! 设计要点（ARCHITECTURE §9 / ADR-002）：
//! - 只搜索"当前会话当前可用 scrollback 快照"——调用方传入快照行数组，
//!   引擎不跨会话、不读持久化历史（RT-08-01）；
//! - 字面匹配，默认大小写不敏感（RT-08-02）；
//! - generation/token：查询变更时旧任务失效，即使晚完成也不得提交结果
//!   （RT-08-18/20）；
//! - 分批处理 + 主动让出，超时标记"搜索中/不完整"而非误报"未找到"
//!   （RT-08-19/22）；
//! - 每会话独立持有实例（RT-08-10/17）。

/** 一处匹配：所在行（0-based，相对快照）与列（0-based，字符索引）。 */
export interface FindMatch {
  row: number;
  column: number;
  /** 命中的原文（用于导航/高亮定位，可能含 Unicode）。 */
  text: string;
}

/**
 * 查找选项（每会话独立保存，RT-08-10）。
 * generation 在每次查询变更时递增；旧任务即使晚完成也不得提交结果
 * （RT-08-18/20）。
 */
export interface FindOptions {
  /** 查询文本；空查询不匹配任何内容（RT-08-05）。 */
  query: string;
  /** true = 区分大小写，默认 false。 */
  caseSensitive: boolean;
  generation: number;
}

/** 结果状态：区分"已完成"与"搜索中/不完整"（RT-08-22）。 */
export type FindResultState = "idle" | "searching" | "complete" | "incomplete" | "error";

export interface FindResult {
  state: FindResultState;
  generation: number;
  matches: FindMatch[];
  /** 当前匹配在 matches 中的下标；无匹配为 -1。 */
  currentIndex: number;
  /** 是否因超预算只搜索了部分行（RT-08-22）。 */
  truncated: boolean;
}

export function emptyResult(generation = 0): FindResult {
  return { state: "idle", generation, matches: [], currentIndex: -1, truncated: false };
}

/**
 * 在快照的单行中查找所有字面匹配（允许重叠）。
 *
 * 对 `query` 中的正则元字符不做任何解释（字面匹配，RT-08-02）。
 * 大小写折叠使用 `toLowerCase()`，与 xterm 显示文本一致。
 */
export function findInLine(line: string, query: string, caseSensitive: boolean): FindMatch[] {
  if (!query) return [];
  const haystack = caseSensitive ? line : line.toLowerCase();
  const needle = caseSensitive ? query : query.toLowerCase();
  const matches: FindMatch[] = [];
  let from = 0;
  while (from <= haystack.length - needle.length) {
    const at = haystack.indexOf(needle, from);
    if (at < 0) break;
    matches.push({ row: 0, column: at, text: line.slice(at, at + needle.length) });
    // 前进一个字符，允许重叠匹配（例如 "aa" 在 "aaa" 中出现 2 次）。
    from = at + 1;
  }
  return matches;
}

/**
 * 计算一次查找的全部结果（同步版本，用于测试与小快照）。
 * 结果带 generation；调用方负责只提交最新 generation 的结果。
 */
export function runFind(
  snapshot: readonly string[],
  options: FindOptions,
  generation: number,
): FindResult {
  if (!options.query) return emptyResult(generation);
  const matches: FindMatch[] = [];
  for (let row = 0; row < snapshot.length; row += 1) {
    for (const match of findInLine(snapshot[row], options.query, options.caseSensitive)) {
      matches.push({ ...match, row });
    }
  }
  return {
    state: "complete",
    generation,
    matches,
    currentIndex: matches.length > 0 ? 0 : -1,
    truncated: false,
  };
}

/** 下一项导航：环绕（RT-08-03）。无匹配时返回 -1 且不改变外部滚动位置。 */
export function nextIndex(result: FindResult): number {
  if (result.matches.length === 0) return -1;
  return (result.currentIndex + 1) % result.matches.length;
}

/** 上一项导航：环绕（RT-08-03）。 */
export function previousIndex(result: FindResult): number {
  if (result.matches.length === 0) return -1;
  return (result.currentIndex - 1 + result.matches.length) % result.matches.length;
}

/** 状态栏文案：当前/总数、无结果、搜索中/不完整（RT-08-05/14/22）。 */
export function statusText(result: FindResult, options: FindOptions): string {
  if (!options.query) return "";
  if (result.generation !== options.generation) return "";
  if (result.state === "searching" || result.state === "incomplete") {
    return result.truncated ? "搜索中（结果不完整）" : "搜索中…";
  }
  if (result.state === "error") return "查找出错";
  if (result.state === "idle") return "";
  if (result.matches.length === 0) return "未找到";
  return `${result.currentIndex + 1}/${result.matches.length}`;
}


/** 判定是否为查找快捷键（⌘F / Ctrl+F）。供 findBar 与测试共用同一实现。 */
export function isFindShortcut(event: {
  type: string;
  metaKey: boolean;
  ctrlKey: boolean;
  key: string;
}): boolean {
  const meta = event.metaKey || event.ctrlKey;
  return event.type === "keydown" && meta && event.key.toLowerCase() === "f";
}
