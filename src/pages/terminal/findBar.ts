//! 终端查找栏 UI（PRD §8 / RT-08-03~16）。每会话独立一个实例。
//!
//! - ⌘F / Ctrl+F 打开（平台自动判定，RT-08-08）；
//! - Enter 下一项、Shift+Enter 上一项、Escape 关闭（RT-08-09）；
//! - Tab 顺序：查询框 → 上一项 → 下一项 → 关闭（RT-08-13）；
//! - 仅当匹配在视口外时滚动（RT-08-07）；
//! - 当前匹配与其他匹配不同样式（RT-08-04）；
//! - 语义标签与状态播报（RT-08-15/16）。

import type { Terminal } from "@xterm/xterm";
import type { IDecoration } from "@xterm/xterm";
import {
  type FindOptions,
  type FindResult,
  type FindMatch,
  emptyResult,
  isFindShortcut,
  nextIndex,
  previousIndex,
  runFind,
  statusText,
} from "../../stores/findEngine";
import { FindTaskRunner, runFindTask } from "../../stores/findTask";

export class FindBarController {
  private readonly terminal: Terminal;
  private readonly host: HTMLElement;
  private readonly runner = new FindTaskRunner();
  private options: FindOptions = { query: "", caseSensitive: false, generation: 0 };
  private result: FindResult = emptyResult();
  private decorations: IDecoration[] = [];
  private open = false;
  private onAnnounce: (message: string) => void;
  /** 本控制器专属的查找栏元素，构造时创建并缓存，绝不与其它会话共享。 */
  private barElement!: HTMLElement;

  constructor(terminal: Terminal, host: HTMLElement, onAnnounce: (message: string) => void) {
    this.terminal = terminal;
    this.host = host;
    this.onAnnounce = onAnnounce;
    this.render();
  }

  /** 打开/聚焦查找栏（打开时选中已有查询，RT-08-12）。 */
  show(): void {
    this.open = true;
    this.barElement.classList.add("visible");
    const input = this.input;
    input.focus();
    input.select();
    // 重开查找栏时用保留的查询重跑，恢复高亮/计数（RT-08-10/12）。
    if (this.options.query) this.search();
  }

  /** 关闭：清高亮/计数但保留查询与大小写选项（RT-08-10）。 */
  close(): void {
    this.open = false;
    this.barElement.classList.remove("visible");
    this.runner.close();
    this.options = { ...this.options, generation: this.runner.currentGeneration() };
    this.result = emptyResult(this.options.generation);
    this.clearDecorations();
    this.updateStatus();
  }

  isOpen(): boolean {
    return this.open;
  }

  /** 处理终端键盘事件；返回 true 表示已消费（RT-08-08/09）。 */
  handleTerminalKey(event: KeyboardEvent): boolean {
    if (!isFindShortcut(event)) return false;
    // 阻止 WebView 原生页面查找接管（RT-08-08）。
    event.preventDefault();
    this.show();
    return true;
  }

  /** 终端新输出/缓冲淘汰时，基于当前快照重算结果（RT-08-06）。 */
  refreshSnapshot(): void {
    if (!this.open || !this.options.query) return;
    this.search();
  }

  private get element(): HTMLElement {
    return this.barElement;
  }

  private get input(): HTMLInputElement {
    return this.element.querySelector<HTMLInputElement>(".find-input")!;
  }

  private render(): void {
    const bar = document.createElement("div");
    bar.className = "find-bar";
    bar.setAttribute("role", "search");
    bar.setAttribute("aria-label", "终端查找");
    bar.innerHTML = `
      <input class="find-input" type="text" aria-label="查找内容"
             placeholder="查找…" autocomplete="off" />
      <label class="find-case"><input type="checkbox" class="find-case-input"
             aria-label="区分大小写" /> Aa</label>
      <span class="find-count" role="status" aria-live="polite"></span>
      <button type="button" class="find-prev" aria-label="上一项">↑</button>
      <button type="button" class="find-next" aria-label="下一项">↓</button>
      <button type="button" class="find-close" aria-label="关闭查找">×</button>`;
    this.host.append(bar);
    this.barElement = bar;

    const input = bar.querySelector<HTMLInputElement>(".find-input")!;
    input.addEventListener("input", () => {
      this.options.query = input.value;
      this.search();
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        if (event.shiftKey) this.previous();
        else this.next();
      } else if (event.key === "Escape") {
        event.preventDefault();
        this.close();
      }
    });
    bar.querySelector<HTMLInputElement>(".find-case-input")!.addEventListener("change", (event) => {
      this.options.caseSensitive = (event.target as HTMLInputElement).checked;
      this.search();
    });
    bar.querySelector<HTMLButtonElement>(".find-prev")!.addEventListener("click", () => this.previous());
    bar.querySelector<HTMLButtonElement>(".find-next")!.addEventListener("click", () => this.next());
    bar.querySelector<HTMLButtonElement>(".find-close")!.addEventListener("click", () => this.close());
    // Escape 绑定在容器上，焦点位于复选框/按钮时也能关闭（RT-08-09）。
    bar.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        this.close();
      }
    });
  }

  private search(): void {
    this.options = this.runner.begin({
      query: this.options.query,
      caseSensitive: this.options.caseSensitive,
    });
    const generation = this.options.generation;
    const snapshot = this.snapshot();
    void runFindTask(snapshot, this.options, this.runner.isCancelled(generation)).then((result) => {
      const submitted = this.runner.submit(result);
      if (!submitted) return; // 过期任务不得覆盖最新结果（RT-08-20）
      this.result = submitted;
      this.applyDecorations();
      this.updateStatus();
    });
  }

  /** 从 xterm 的 normal buffer 读取当前可见 scrollback 快照（RT-08-01）。 */
  private snapshot(): string[] {
    const buffer = this.terminal.buffer.normal;
    const lines: string[] = [];
    for (let row = 0; row < buffer.length; row += 1) {
      const line = buffer.getLine(row);
      lines.push(line ? line.translateToString(true) : "");
    }
    return lines;
  }

  private navigate(index: number): void {
    if (index < 0) {
      this.onAnnounce("未找到");
      return; // 无匹配不改滚动位置（RT-08-14）
    }
    this.result = { ...this.result, currentIndex: index };
    this.applyDecorations();
    this.updateStatus();
    this.scrollToMatch(this.result.matches[index]);
  }

  next(): void {
    this.navigate(nextIndex(this.result));
  }

  previous(): void {
    this.navigate(previousIndex(this.result));
  }

  /** 仅当匹配不在视口内时滚动（RT-08-07）。 */
  private scrollToMatch(match: FindMatch): void {
    const buffer = this.terminal.buffer.active;
    const viewportTop = buffer.viewportY;
    const viewportBottom = viewportTop + this.terminal.rows - 1;
    if (match.row < viewportTop || match.row > viewportBottom) {
      const offset = Math.max(0, match.row - Math.floor(this.terminal.rows / 2));
      this.terminal.scrollToLine(offset);
    }
  }

  /** 当前匹配与其他匹配使用不同 class（RT-08-04）。 */
  private applyDecorations(): void {
    this.clearDecorations();
    this.result.matches.forEach((match, index) => {
      const absoluteRow = match.row - this.terminal.buffer.active.viewportY;
      if (absoluteRow < 0 || absoluteRow >= this.terminal.rows) return;
      const marker = this.terminal.registerMarker(absoluteRow - this.terminal.buffer.active.cursorY);
      if (!marker) return;
      const decoration = this.terminal.registerDecoration({
        marker,
        x: match.column,
        width: Math.max(1, match.text.length),
      });
      if (!decoration) return;
      decoration.onRender((element) => {
        element.classList.add("find-highlight");
        if (index === this.result.currentIndex) element.classList.add("find-highlight-current");
      });
      this.decorations.push(decoration);
    });
  }

  private clearDecorations(): void {
    for (const decoration of this.decorations) decoration.dispose();
    this.decorations = [];
  }

  private updateStatus(): void {
    const text = statusText(this.result, this.options);
    this.element.querySelector<HTMLElement>(".find-count")!.textContent = text;
    if (text === "未找到" || text.startsWith("搜索中")) this.onAnnounce(text);
  }

  dispose(): void {
    this.runner.close();
    this.clearDecorations();
    this.barElement.remove();
  }
}
