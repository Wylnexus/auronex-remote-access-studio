//! 分批查找任务调度（RT-08-17~22）：generation 取消、协作式让出、
//! 资源预算、异常隔离。每会话独立持有一个 `FindTaskRunner`。

import {
  findInLine,
  type FindMatch,
  type FindOptions,
  type FindResult,
  emptyResult,
} from "./findEngine";

/** 候选预算（ADR-007 待确认）：单批扫描行数与总时间上限。 */
export const CANDIDATE_FIND_BATCH_LINES = 256;
export const CANDIDATE_FIND_TIME_BUDGET_MS = 16;

/** 让出执行机会：优先让终端输入/接收/渲染运行（RT-08-19）。 */
export function yieldToTerminal(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

/**
 * 执行一次可取消的分批查找。
 *
 * - `isCancelled()` 返回 true 时立即中止且不提交任何结果（RT-08-18）；
 * - 每 `BATCH_LINES` 行让出一次；超过时间预算则 `truncated=true`，
 *   状态为 `incomplete`（明确标记，不误报"未找到"，RT-08-22）；
 * - 异常被隔离：返回 `state:'error'` 而非抛出，不影响其他会话（RT-08-21）。
 */
export async function runFindTask(
  snapshot: readonly string[],
  options: FindOptions,
  isCancelled: () => boolean,
  batchLines: number = CANDIDATE_FIND_BATCH_LINES,
  timeBudgetMs: number = CANDIDATE_FIND_TIME_BUDGET_MS,
): Promise<FindResult> {
  if (!options.query) return emptyResult(options.generation);
  const started = Date.now();
  const matches: FindMatch[] = [];
  let truncated = false;
  try {
    for (let row = 0; row < snapshot.length; row += 1) {
      if (isCancelled()) return emptyResult(options.generation);
      for (const match of findInLine(snapshot[row], options.query, options.caseSensitive)) {
        matches.push({ ...match, row });
      }
      if ((row + 1) % batchLines === 0) {
        await yieldToTerminal();
        if (isCancelled()) return emptyResult(options.generation);
        if (Date.now() - started > timeBudgetMs) {
          truncated = true;
          break;
        }
      }
    }
  } catch {
    return {
      state: "error",
      generation: options.generation,
      matches: [],
      currentIndex: -1,
      truncated: false,
    };
  }
  return {
    state: truncated ? "incomplete" : "complete",
    generation: options.generation,
    matches,
    currentIndex: matches.length > 0 ? 0 : -1,
    truncated,
  };
}

/**
 * 每会话的查找任务管理器：只提交最新 generation 的结果。
 * 一个会话的异常/取消不影响其他会话（RT-08-17/21）。
 */
export class FindTaskRunner {
  private generation = 0;
  private cancelled = false;

  /** 开始新查询：立即使旧任务失效（RT-08-18）。 */
  begin(options: Omit<FindOptions, "generation">): FindOptions {
    this.generation += 1;
    this.cancelled = false;
    return { ...options, generation: this.generation };
  }

  /** 当前 generation 的取消谓词（传给 `runFindTask`）。 */
  isCancelled(generation: number): () => boolean {
    return () => this.cancelled || this.generation !== generation;
  }

  /** 关闭查找：递增 generation 使所有在途任务失效（RT-08-10）。 */
  close(): void {
    this.generation += 1;
    this.cancelled = true;
  }

  /**
   * 只提交最新 generation 的结果；过期结果一律丢弃（RT-08-20）。
   * 返回 null 表示结果已过期、调用方不得更新 UI。
   */
  submit(result: FindResult): FindResult | null {
    if (result.generation !== this.generation || this.cancelled) return null;
    return result;
  }

  currentGeneration(): number {
    return this.generation;
  }
}
