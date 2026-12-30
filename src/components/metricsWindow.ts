//! 独立的浮动资源监控窗口（不占用右侧导航栏，不与 SFTP 面板嵌套）。
//! 由底部状态栏的“资源监控”按钮打开/关闭；窗口可拖动，关闭时自动退订轮询。

import { hostMetricsMonitor } from "../stores/hostMetrics";
import { renderMetricsPanelHtml } from "./metricsView";

const WINDOW_ID = "metrics-window";
let unsubscribe: (() => void) | null = null;

function renderBody(): void {
  const win = document.getElementById(WINDOW_ID);
  if (!win) return;
  const body = win.querySelector<HTMLElement>(".metrics-window-body");
  if (body) body.innerHTML = renderMetricsPanelHtml(hostMetricsMonitor.current());
}

/** 打开独立资源监控悬浮窗口（已打开则仅置前）。 */
export function openMetricsWindow(): void {
  let win = document.getElementById(WINDOW_ID);
  if (win) {
    win.hidden = false;
    renderBody();
    return;
  }
  win = document.createElement("div");
  win.id = WINDOW_ID;
  win.className = "metrics-window";
  win.setAttribute("role", "dialog");
  win.setAttribute("aria-label", "资源监控");
  win.innerHTML = `
    <header class="metrics-window-head" title="拖动可移动窗口">
      <span class="metrics-window-title">资源监控</span>
      <button type="button" class="icon-btn" id="metrics-window-close" aria-label="关闭资源监控" title="关闭">×</button>
    </header>
    <div class="metrics-window-body"></div>`;
  document.body.append(win);
  win.querySelector<HTMLButtonElement>("#metrics-window-close")?.addEventListener("click", () => {
    closeMetricsWindow();
  });
  wireDrag(win);
  unsubscribe = hostMetricsMonitor.subscribe(() => renderBody());
  renderBody();
}

/** 关闭资源监控窗口并停止订阅。 */
export function closeMetricsWindow(): void {
  document.getElementById(WINDOW_ID)?.remove();
  unsubscribe?.();
  unsubscribe = null;
}

/** 切换打开/关闭状态。 */
export function toggleMetricsWindow(): void {
  const win = document.getElementById(WINDOW_ID);
  if (win && !win.hidden) closeMetricsWindow();
  else openMetricsWindow();
}

export function isMetricsWindowOpen(): boolean {
  const win = document.getElementById(WINDOW_ID);
  return Boolean(win && !win.hidden);
}

function wireDrag(win: HTMLElement): void {
  const head = win.querySelector<HTMLElement>(".metrics-window-head");
  if (!head) return;
  let startX = 0;
  let startY = 0;
  let originLeft = 0;
  let originTop = 0;
  let dragging = false;
  head.addEventListener("pointerdown", (event) => {
    if ((event.target as HTMLElement).closest("button")) return;
    dragging = true;
    startX = event.clientX;
    startY = event.clientY;
    const rect = win.getBoundingClientRect();
    originLeft = rect.left;
    originTop = rect.top;
    head.setPointerCapture(event.pointerId);
  });
  head.addEventListener("pointermove", (event) => {
    if (!dragging) return;
    const maxLeft = Math.max(0, window.innerWidth - win.offsetWidth);
    const maxTop = Math.max(0, window.innerHeight - win.offsetHeight);
    const left = Math.min(maxLeft, Math.max(0, originLeft + event.clientX - startX));
    const top = Math.min(maxTop, Math.max(0, originTop + event.clientY - startY));
    win.style.left = `${left}px`;
    win.style.top = `${top}px`;
    win.style.right = "auto";
    win.style.bottom = "auto";
  });
  const stop = (): void => {
    dragging = false;
  };
  head.addEventListener("pointerup", stop);
  head.addEventListener("pointercancel", stop);
}
