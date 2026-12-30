//! 资源监控展示：底部实时状态栏与右侧导航栏资源监控框共用的文案与渲染。

import { metricsFields, type HostMetricsView } from "../stores/hostMetrics";
import { escapeHtml } from "./html";

/** 底部状态栏单行文案（与图 2 一致：CPU/内存/磁盘/↑↓网络/负载/延迟）。 */
export function formatMetricsBarText(view: HostMetricsView): string {
  if (!view.connected) return "未连接 · 连接 SSH 后显示实时资源监控";
  const f = metricsFields(view);
  const host = view.hostLabel ? `${view.hostLabel} · ` : "";
  return `${host}CPU ${f.cpu}  内存 ${f.memory}  磁盘 ${f.disk}  ↑ ${f.netUp} ↓ ${f.netDown}  负载 ${f.load}  ${f.latency}`;
}

/** 右侧导航栏资源监控框 HTML（多行对齐显示同样的信息）。 */
export function renderMetricsPanelHtml(view: HostMetricsView): string {
  if (!view.connected) {
    return `<div class="metrics-box" id="sftp-metrics"><div class="metrics-box-title">资源监控</div><div class="metrics-box-empty">未连接 SSH，连接后显示实时指标</div></div>`;
  }
  const f = metricsFields(view);
  const rows: Array<[string, string]> = [
    ["CPU", f.cpu],
    ["内存", f.memory],
    ["磁盘", f.disk],
    ["↑ 上行", f.netUp],
    ["↓ 下行", f.netDown],
    ["负载", f.load],
    ["延迟", f.latency],
  ];
  return `<div class="metrics-box" id="sftp-metrics">
    <div class="metrics-box-title" title="${escapeHtml(view.hostLabel)}">资源监控 · ${escapeHtml(view.hostLabel || "当前主机")}</div>
    <div class="metrics-box-grid">${rows
      .map(
        ([label, value]) =>
          `<div class="metrics-row"><span class="metrics-label">${escapeHtml(label)}</span><span class="metrics-value">${escapeHtml(value)}</span></div>`,
      )
      .join("")}</div>
  </div>`;
}
