import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  computeHostMetrics,
  EMPTY_METRICS,
  formatByteSize,
  formatLatency,
  formatMemUsedTotal,
  formatPercent,
  formatRate,
  metricsFields,
  METRICS_POLL_MS,
} from "../stores/hostMetrics";
import { formatMetricsBarText, renderMetricsPanelHtml } from "../components/metricsView";
import type { HostMetricsSample } from "../services/tauri_api/ssh";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

function sample(overrides: Partial<HostMetricsSample> = {}): HostMetricsSample {
  return {
    cpuTotal: 1000,
    cpuIdle: 800,
    memTotalKb: 16_384_000,
    memAvailableKb: 8_192_000,
    diskTotalKb: 102_400,
    diskUsedKb: 35_840,
    netRxBytes: 2048,
    netTxBytes: 4096,
    load1: 0.34,
    cwd: "/data",
    latencyMs: 3,
    ...overrides,
  };
}

describe("远端主机实时资源监控（纯逻辑计算，C28）", () => {
  it("首次采样给出内存/磁盘/负载/延迟，CPU% 与网络速率为 —（需两次差分）", () => {
    const view = computeHostMetrics(null, 0, sample(), 1000, "10.0.0.1");
    expect(view.connected).toBe(true);
    expect(view.hostLabel).toBe("10.0.0.1");
    expect(view.cpuPercent).toBeNull();
    expect(view.netUpBps).toBeNull();
    expect(view.netDownBps).toBeNull();
    expect(view.memUsedBytes).toBe(8_192_000 * 1024);
    expect(view.memTotalBytes).toBe(16_384_000 * 1024);
    expect(view.diskPercent).toBe(35);
    expect(view.load1).toBe(0.34);
    expect(view.latencyMs).toBe(3);
    expect(view.cwd).toBe("/data");
  });

  it("两次采样差分计算 CPU% 与上下行速率（B/s）", () => {
    const first = sample();
    const second = sample({
      cpuTotal: 1100,
      cpuIdle: 870, // Δtotal=100, Δidle=70 → CPU=30%
      netRxBytes: 2048 + 4096, // 2 秒 4096B → 2048B/s
      netTxBytes: 4096 + 1024, // 2 秒 1024B → 512B/s
    });
    const view = computeHostMetrics(first, 1000, second, 3000, "10.0.0.1");
    expect(view.cpuPercent).toBeCloseTo(30, 5);
    expect(view.netDownBps).toBeCloseTo(2048, 5);
    expect(view.netUpBps).toBeCloseTo(512, 5);
    const f = metricsFields(view);
    expect(f.cpu).toBe("30%");
    expect(f.memory).toBe("7.8G/15.6G");
    expect(f.disk).toBe("35%");
    expect(f.netUp).toBe("512B/s");
    expect(f.netDown).toBe("2.0K/s");
    expect(f.load).toBe("0.34");
    expect(f.latency).toBe("3 毫秒");
  });

  it("不支持的指标返回 —，不猜测假数据", () => {
    const view = computeHostMetrics(null, 0, sample({
      cpuTotal: null,
      cpuIdle: null,
      memTotalKb: null,
      memAvailableKb: null,
      diskTotalKb: null,
      diskUsedKb: null,
      netRxBytes: null,
      netTxBytes: null,
      load1: null,
      cwd: null,
    }), 1000, "10.0.0.1");
    const f = metricsFields(view);
    for (const [key, value] of Object.entries(f)) {
      if (key !== "latency") expect(value).toBe("—");
    }
    expect(f.latency).toBe("3 毫秒");
    expect(formatPercent(null)).toBe("—");
    expect(formatRate(null)).toBe("—");
    expect(formatByteSize(null)).toBe("—");
    expect(formatLatency(null)).toBe("—");
    expect(formatMemUsedTotal(null, null)).toBe("—");
  });

  it("底部状态栏与右侧资源监控框输出同样字段，未连接时显示占位", () => {
    const text = formatMetricsBarText(computeHostMetrics(null, 0, sample(), 1000, "10.10.10.10"));
    for (const fragment of ["10.10.10.10", "CPU", "内存", "磁盘", "↑", "↓", "负载", "毫秒"]) {
      expect(text).toContain(fragment);
    }
    expect(formatMetricsBarText(EMPTY_METRICS)).toContain("未连接");
    const html = renderMetricsPanelHtml(computeHostMetrics(null, 0, sample(), 1000, "10.10.10.10"));
    expect(html).toContain('id="sftp-metrics"');
    expect(html).toContain("资源监控");
    expect(html).toContain("7.8G/15.6G");
    expect(html).toContain("35%");
    expect(html).toContain("3 毫秒");
    expect(renderMetricsPanelHtml(EMPTY_METRICS)).toContain("未连接 SSH");
  });
});

describe("右上角通知 + 拖拽目标目录 + 实时指标接线（C28 静态契约）", () => {
  const css = read("src/styles.css");
  const main = read("src/main.ts");
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const metricsStore = read("src/stores/hostMetrics.ts");
  const notices = read("src/components/notices.ts");
  const sshRs = read("src-tauri/src/commands/ssh_commands.rs");
  const manager = read("src-tauri/auronex-core/src/adapters/ssh/manager.rs");

  it("右上角通知框多条堆叠、自动消失、可关闭", () => {
    expect(notices).toContain("export function showTopRightNotice");
    expect(notices).toContain('region.id = "app-notice-region"');
    expect(notices).toContain("window.setTimeout(remove");
    expect(notices).toContain('close.setAttribute("aria-label", "关闭通知")');
    expect(css).toContain(".app-notice-region {");
    expect(css).toContain("top: 12px;");
    expect(css).toContain("right: 12px;");
    expect(css).toContain(".app-notice-error {");
  });

  it("底部实时状态栏与独立浮动资源监控窗口共享轮询数据（C29：监控不再嵌在右栏）", () => {
    const windowSrc = read("src/components/metricsWindow.ts");
    expect(METRICS_POLL_MS).toBe(2000);
    expect(metricsStore).toContain("export class HostMetricsMonitor");
    expect(metricsStore).toContain("setInterval(() => void this.poll(), METRICS_POLL_MS)");
    expect(main).toContain('id="metrics-bar"');
    expect(main).toContain("hostMetricsMonitor.subscribe");
    expect(main).toContain('id="bottom-left-toggle"');
    expect(main).toContain('icon("chevronsRight", 14)');
    expect(main).toContain('icon("chevronsLeft", 14)');
    expect(main).not.toContain("<span>主机</span>");
    expect(main).not.toContain("<span>SFTP</span>");
    expect(main).toContain("bottom-right-toggle");
    expect(sftp).toContain('data-sftp-action="metrics-window"');
    expect(windowSrc).toContain('win.id = WINDOW_ID');
    expect(windowSrc).toContain("hostMetricsMonitor.subscribe");
    expect(sftp).not.toContain("renderMetricsPanelHtml");
    expect(sftp).not.toContain('id="sftp-metrics"');
    expect(css).toContain(".metrics-bar {");
    expect(css).toContain(".metrics-window {");
    expect(css).toContain(".metrics-bar-btn {");
    expect(sshRs).toContain("pub async fn ssh_metrics");
    expect(manager).toContain("pub async fn sample_metrics");
    expect(manager).toContain("exec_capture");
  });

  it("拖拽到终端区域查 SSH shell cwd，拖到 SFTP 面板取 SFTP 当前路径，上传后右上角通知", () => {
    expect(sftp).toContain("resolveDropDir");
    expect(sftp).toContain("sshCurrentDir(sessionId)");
    expect(sftp).toContain("this.dropOverPanel = Boolean");
    expect(sftp).toContain("dropTargetPath");
    expect(sftp).toContain("displayDir");
    expect(sftp).toContain("释放以上传到 ${escapeHtml(displayDir(this.dropOverlayPath))}");
    expect(sftp).not.toContain('${escapeHtml(this.dropOverlayPath)}/');
    expect(sftp).toContain("showTopRightNotice(summary, \"info\")");
    expect(sftp).toContain("showTopRightNotice(message, \"error\")");
    expect(sftp).toContain("claimDrop");
    expect(sshRs).toContain("pub async fn ssh_current_dir");
    expect(manager).toContain("pub async fn current_dir");
    expect(manager).toContain("SHELL_CWD_SNIPPET");
  });
});
