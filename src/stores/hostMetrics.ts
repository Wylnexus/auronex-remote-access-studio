//! 远端主机资源监控（纯逻辑 + 轮询器）：CPU%、内存 已用/总量、磁盘%、网络
//! 上行/下行速率、负载、延迟（毫秒）与终端当前目录。
//! 数据来自当前活动 SSH 会话的只读 exec 采样（不占用终端 PTY，不污染输出）。

import { sshMetrics, type HostMetricsSample } from "../services/tauri_api/ssh";

/** 轮询间隔（毫秒）。 */
export const METRICS_POLL_MS = 2000;

export interface HostMetricsView {
  /** 是否有活动 SSH 会话并拿到过采样。 */
  connected: boolean;
  hostLabel: string;
  cpuPercent: number | null;
  memUsedBytes: number | null;
  memTotalBytes: number | null;
  diskPercent: number | null;
  netUpBps: number | null;
  netDownBps: number | null;
  load1: number | null;
  latencyMs: number | null;
  /** 交互式 shell 的当前工作目录（用于拖拽上传到终端当前目录）。 */
  cwd: string | null;
}

export const EMPTY_METRICS: HostMetricsView = {
  connected: false,
  hostLabel: "",
  cpuPercent: null,
  memUsedBytes: null,
  memTotalBytes: null,
  diskPercent: null,
  netUpBps: null,
  netDownBps: null,
  load1: null,
  latencyMs: null,
  cwd: null,
};

function clampPercent(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(100, Math.max(0, value));
}

/**
 * 把两次原始采样（间隔 prevAtMs→nowMs）换算成可显示的指标：
 * CPU% = 1 - Δidle/Δtotal；网络速率 = Δbytes/Δt；内存/磁盘为静态快照。
 * 首次采样（无 prev）时 CPU% 与网络速率为 null（显示“—”），其余指标立即可用。
 */
export function computeHostMetrics(
  prev: HostMetricsSample | null,
  prevAtMs: number,
  sample: HostMetricsSample,
  nowMs: number,
  hostLabel: string,
): HostMetricsView {
  let cpuPercent: number | null = null;
  if (
    prev &&
    prev.cpuTotal !== null &&
    prev.cpuIdle !== null &&
    sample.cpuTotal !== null &&
    sample.cpuIdle !== null
  ) {
    const totalDelta = sample.cpuTotal - prev.cpuTotal;
    const idleDelta = sample.cpuIdle - prev.cpuIdle;
    if (totalDelta > 0 && idleDelta >= 0) {
      cpuPercent = clampPercent(100 * (1 - idleDelta / totalDelta));
    }
  }
  let netUpBps: number | null = null;
  let netDownBps: number | null = null;
  const dtSec = (nowMs - prevAtMs) / 1000;
  if (prev && dtSec > 0.05) {
    if (prev.netTxBytes !== null && sample.netTxBytes !== null) {
      netUpBps = Math.max(0, (sample.netTxBytes - prev.netTxBytes) / dtSec);
    }
    if (prev.netRxBytes !== null && sample.netRxBytes !== null) {
      netDownBps = Math.max(0, (sample.netRxBytes - prev.netRxBytes) / dtSec);
    }
  }
  const memTotalBytes = sample.memTotalKb !== null ? sample.memTotalKb * 1024 : null;
  const memUsedBytes =
    sample.memTotalKb !== null && sample.memAvailableKb !== null
      ? Math.max(0, (sample.memTotalKb - sample.memAvailableKb) * 1024)
      : null;
  const diskPercent =
    sample.diskTotalKb !== null && sample.diskUsedKb !== null && sample.diskTotalKb > 0
      ? clampPercent((100 * sample.diskUsedKb) / sample.diskTotalKb)
      : null;
  return {
    connected: true,
    hostLabel,
    cpuPercent,
    memUsedBytes,
    memTotalBytes,
    diskPercent,
    netUpBps,
    netDownBps,
    load1: sample.load1,
    latencyMs: sample.latencyMs,
    cwd: sample.cwd,
  };
}

/** 字节大小格式化（B/K/M/G/T，1 位小数）。 */
export function formatByteSize(bytes: number | null): string {
  if (bytes === null || !Number.isFinite(bytes)) return "—";
  const units = ["B", "K", "M", "G", "T"];
  let value = Math.max(0, bytes);
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(unit === 0 ? 0 : 1)}${units[unit]}`;
}

export function formatRate(bytesPerSecond: number | null): string {
  return bytesPerSecond === null ? "—" : `${formatByteSize(bytesPerSecond)}/s`;
}

export function formatPercent(value: number | null): string {
  return value === null ? "—" : `${Math.round(value)}%`;
}

export function formatLoad(value: number | null): string {
  return value === null ? "—" : value.toFixed(2);
}

export function formatLatency(ms: number | null): string {
  return ms === null ? "—" : `${Math.round(ms)} 毫秒`;
}

export function formatMemUsedTotal(used: number | null, total: number | null): string {
  return used === null || total === null
    ? "—"
    : `${formatByteSize(used)}/${formatByteSize(total)}`;
}

/** 监控文本项（底部状态栏与右侧资源监控框共用，保证两处一致）。 */
export interface MetricsFields {
  cpu: string;
  memory: string;
  disk: string;
  netUp: string;
  netDown: string;
  load: string;
  latency: string;
}

export function metricsFields(view: HostMetricsView): MetricsFields {
  return {
    cpu: formatPercent(view.cpuPercent),
    memory: formatMemUsedTotal(view.memUsedBytes, view.memTotalBytes),
    disk: formatPercent(view.diskPercent),
    netUp: formatRate(view.netUpBps),
    netDown: formatRate(view.netDownBps),
    load: formatLoad(view.load1),
    latency: formatLatency(view.latencyMs),
  };
}

/**
 * 活动会话资源监控轮询器：setSession(活跃 SSH 会话 id) 后立即采样并每
 * METRICS_POLL_MS 采样一次；会话结束/采样失败自动停止并回到“未连接”。
 */
export class HostMetricsMonitor {
  private sessionId: string | null = null;
  private hostLabel = "";
  private timer: number | null = null;
  private polling = false;
  private prevRaw: HostMetricsSample | null = null;
  private prevAtMs = 0;
  private view: HostMetricsView = EMPTY_METRICS;
  private readonly listeners = new Set<(view: HostMetricsView) => void>();

  subscribe(listener: (view: HostMetricsView) => void): () => void {
    this.listeners.add(listener);
    listener(this.view);
    return () => {
      this.listeners.delete(listener);
    };
  }

  current(): HostMetricsView {
    return this.view;
  }

  /** 切换监控的 SSH 会话（null = 未连接）。hostLabel 用于展示当前主机。 */
  setSession(sessionId: string | null, hostLabel = ""): void {
    if (sessionId === this.sessionId && hostLabel === this.hostLabel) return;
    this.stopTimer();
    this.sessionId = sessionId;
    this.hostLabel = hostLabel;
    this.prevRaw = null;
    this.prevAtMs = 0;
    this.view = { ...EMPTY_METRICS, hostLabel };
    this.emit();
    if (!sessionId) return;
    void this.poll();
    this.timer = window.setInterval(() => void this.poll(), METRICS_POLL_MS);
  }

  dispose(): void {
    this.stopTimer();
    this.sessionId = null;
    this.listeners.clear();
  }

  private stopTimer(): void {
    if (this.timer !== null) {
      window.clearInterval(this.timer);
      this.timer = null;
    }
  }

  private emit(): void {
    for (const listener of this.listeners) listener(this.view);
  }

  private async poll(): Promise<void> {
    const sessionId = this.sessionId;
    if (!sessionId || this.polling) return;
    this.polling = true;
    try {
      const sample = await sshMetrics(sessionId);
      if (sessionId !== this.sessionId) return;
      const now = Date.now();
      this.view = computeHostMetrics(this.prevRaw, this.prevAtMs, sample, now, this.hostLabel);
      this.prevRaw = sample;
      this.prevAtMs = now;
      this.emit();
    } catch {
      if (sessionId !== this.sessionId) return;
      // 会话结束/采样失败：停止轮询并显示未连接（下次连接会重新 setSession）。
      this.stopTimer();
      this.prevRaw = null;
      this.prevAtMs = 0;
      this.view = { ...EMPTY_METRICS, hostLabel: this.hostLabel };
      this.emit();
    } finally {
      this.polling = false;
    }
  }
}


/** 当前各主机的活动 SSH 会话 id（供只读 cwd 查询；不持久化任何秘密）。 */
const activeSshSessions = new Map<string, string>();

export function setActiveSshSession(hostId: string, sessionId: string | null): void {
  if (sessionId) activeSshSessions.set(hostId, sessionId);
  else activeSshSessions.delete(hostId);
}

export function activeSshSessionForHost(hostId: string): string | null {
  return activeSshSessions.get(hostId) ?? null;
}

export function clearActiveSshSessions(): void {
  activeSshSessions.clear();
}

/** 全应用共享的活动会话资源监控（main.ts 接线，底部栏与右栏订阅）。 */
export const hostMetricsMonitor = new HostMetricsMonitor();
