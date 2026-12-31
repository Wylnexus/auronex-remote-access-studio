//! 应用入口（三栏 SSH 工作台）：
//! 左：主机导航（分组 → IP 主机 → 子会话）；中：主机标签/会话标签/工具栏/终端；
//! 右：SFTP 文件导航（目录树 + 文件列表 + 传输任务）；设置与帮助以浮层打开。
//!
//! - 环境预检不通过或数据库不可用时进入独立提示/恢复视图（不初始化工作区）；
//! - 工作区布局/会话定义由 WorkspaceStore 持久化；连接/终端内容不持久化；
//! - 所有 IPC 经 services/tauri_api；本文件不直接 invoke/listen。

import "./styles.css";
import { escapeHtml } from "./components/html";
import { icon } from "./components/icons";
import { HostSidebar } from "./pages/hosts/hostSidebar";
import { HelpPage } from "./pages/help/helpPage";
import { RecoveryPanel } from "./pages/recovery/recoveryPanel";
import { openLogViewer } from "./pages/recovery/logViewer";
import { SftpSidebar } from "./pages/sftp/sftpPage";
import { TerminalPage } from "./pages/terminal/terminalPage";
import {
  appInfo,
  startupStatus,
  type AppInfo,
  type StartupStatus,
} from "./services/tauri_api/app";
import { listGroups, listHosts, type GroupView, type HostView } from "./services/tauri_api/hosts";
import { initTheme, type ThemeController, type ThemePreference } from "./stores/theme";
import { hostMetricsMonitor } from "./stores/hostMetrics";
import { formatMetricsBarText } from "./components/metricsView";
import { WorkspaceStore } from "./stores/workspaceStore";
import type { SessionLiveStatus } from "./stores/sessionStatus";

const appRoot = document.querySelector<HTMLDivElement>("#app");
if (!appRoot) throw new Error("root container #app not found");
const app: HTMLDivElement = appRoot;

app.innerHTML = `
  <div class="app-shell" id="app-shell">
    <aside class="sidebar-left" id="left-sidebar" aria-label="主机导航"></aside>
    <main class="workspace-main" id="workspace-main">
      <div class="workspace-root" id="workspace-root"></div>
      <div class="special-root" id="special-root" hidden></div>
    </main>
    <aside class="sidebar-right" id="right-sidebar" aria-label="SFTP 文件"></aside>
  </div>
  <footer class="metrics-bar" id="metrics-bar" role="status" aria-live="off">
    <button type="button" class="metrics-bar-btn" id="bottom-left-toggle" title="弹出/收起主机导航栏" aria-label="弹出或收起主机导航栏">${icon("chevronsRight", 14)}</button>
    <span id="metrics-bar-text">未连接 · 连接 SSH 后显示实时资源监控</span>
    <button type="button" class="metrics-bar-btn" id="bottom-right-toggle" title="弹出/收起 SFTP 文件栏" aria-label="弹出或收起 SFTP 文件栏">${icon("chevronsLeft", 14)}</button>
  </footer>
  <div class="overlay-root" id="overlay-root" hidden>
    <div class="overlay-backdrop" data-overlay-close></div>
    <section class="overlay-panel" role="dialog" aria-modal="true" aria-label="设置与帮助">
      <header class="overlay-head">
        <h2 class="overlay-title">设置与帮助</h2>
        <label class="overlay-theme">外观
          <select id="theme-select" aria-label="应用外观">
            <option value="light">浅色</option>
            <option value="system">跟随系统</option>
            <option value="dark">深色</option>
          </select>
        </label>
        <button type="button" class="icon-btn" id="settings-close" title="关闭" aria-label="关闭设置与帮助">${icon("close", 16)}</button>
      </header>
      <div class="settings-root" id="settings-root"></div>
    </section>
  </div>
  <p id="app-status" class="sr-only" role="status" aria-live="polite"></p>`;

const shell = app.querySelector<HTMLElement>("#app-shell")!;
const leftRoot = app.querySelector<HTMLElement>("#left-sidebar")!;
const rightRoot = app.querySelector<HTMLElement>("#right-sidebar")!;
const workspaceRoot = app.querySelector<HTMLElement>("#workspace-root")!;
const specialRoot = app.querySelector<HTMLElement>("#special-root")!;
const overlay = app.querySelector<HTMLElement>("#overlay-root")!;
const settingsRoot = app.querySelector<HTMLElement>("#settings-root")!;
const themeSelect = app.querySelector<HTMLSelectElement>("#theme-select")!;
const statusRegion = app.querySelector<HTMLParagraphElement>("#app-status")!;
const metricsBarText = app.querySelector<HTMLElement>("#metrics-bar-text")!;
hostMetricsMonitor.subscribe((view) => {
  metricsBarText.textContent = formatMetricsBarText(view);
});
const bottomLeftToggle = app.querySelector<HTMLButtonElement>("#bottom-left-toggle");
const bottomRightToggle = app.querySelector<HTMLButtonElement>("#bottom-right-toggle");
bottomLeftToggle?.addEventListener("click", () => {
  const current = store?.get().leftCollapsed ?? true;
  store?.setLeftCollapsed(!current);
});
bottomRightToggle?.addEventListener("click", () => {
  const current = store?.get().rightCollapsed ?? true;
  store?.setRightCollapsed(!current);
});
let lastToggleState = "";
function syncBottomToggles(): void {
  if (!store) return;
  const ws = store.get();
  const key = `${ws.leftCollapsed}:${ws.rightCollapsed}`;
  if (key === lastToggleState) return;
  lastToggleState = key;
  bottomLeftToggle?.classList.toggle("active", !ws.leftCollapsed);
  bottomRightToggle?.classList.toggle("active", !ws.rightCollapsed);
  bottomLeftToggle?.setAttribute("aria-pressed", String(!ws.leftCollapsed));
  bottomRightToggle?.setAttribute("aria-pressed", String(!ws.rightCollapsed));
}
// 由 store 订阅实时同步按钮高亮（无需轮询）。

let hosts: HostView[] = [];
let groups: GroupView[] = [];
let startup: StartupStatus | null = null;
let appInfoData: AppInfo | null = null;
let theme: ThemeController | null = null;
let store: WorkspaceStore | null = null;
let sidebar: HostSidebar | null = null;
let terminal: TerminalPage | null = null;
let sftp: SftpSidebar | null = null;
let helpPage: HelpPage | null = null;
let recoveryPanel: RecoveryPanel | null = null;
let settingsOpen = false;
let liveStatuses = new Map<string, SessionLiveStatus>();

function announce(message: string): void {
  statusRegion.textContent = message;
}

// ---------------------------------------------------------------- 主题

function initThemeControl(): void {
  let storage: Storage | null = null;
  try {
    storage = window.localStorage;
  } catch {
    storage = null;
  }
  const matchMediaFn =
    typeof window.matchMedia === "function" ? window.matchMedia.bind(window) : undefined;
  theme = initTheme(document.documentElement, storage, matchMediaFn);
  themeSelect.value = theme.getPreference();
  themeSelect.addEventListener("change", () => {
    theme?.setPreference(themeSelect.value as ThemePreference);
  });
}

// ---------------------------------------------------------------- 设置与帮助浮层

function openSettings(): void {
  if (settingsOpen || !startup || !appInfoData) return;
  settingsOpen = true;
  overlay.hidden = false;
  if (helpPage) {
    helpPage.dispose();
    helpPage = null;
  }
  settingsRoot.innerHTML = "";
  helpPage = new HelpPage(settingsRoot, {
    appInfo: appInfoData,
    startup,
    onBack: () => closeSettings(),
    onDataChanged: () => {
      void reloadData();
    },
  });
  void helpPage.init();
  app.querySelector<HTMLButtonElement>("#settings-close")?.focus();
  shell.classList.add("overlay-open");
}

function closeSettings(): void {
  if (!settingsOpen) return;
  settingsOpen = false;
  overlay.hidden = true;
  helpPage?.dispose();
  helpPage = null;
  settingsRoot.innerHTML = "";
  shell.classList.remove("overlay-open");
}

app.querySelector<HTMLButtonElement>("#settings-close")?.addEventListener("click", closeSettings);
overlay.querySelector<HTMLElement>("[data-overlay-close]")?.addEventListener("click", closeSettings);
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && settingsOpen) {
    event.preventDefault();
    closeSettings();
  }
  if ((event.metaKey || event.ctrlKey) && event.key === ",") {
    event.preventDefault();
    if (settingsOpen) closeSettings();
    else openSettings();
  }
});

// ---------------------------------------------------------------- 数据与工作区

async function loadData(): Promise<void> {
  [hosts, groups] = await Promise.all([
    listHosts().catch(() => [] as HostView[]),
    listGroups().catch(() => [] as GroupView[]),
  ]);
  const validIds = new Set(hosts.map((host) => host.id));
  store?.prune(validIds);
  sidebar?.setData(hosts, groups);
  terminal?.setHosts(hosts);
  sftp?.setHosts(hosts);
}

async function reloadData(): Promise<void> {
  await loadData();
  if (startup && !startup.db.available) {
    await showSpecialState();
  }
}

function disposeWorkspace(): void {
  terminal?.dispose();
  terminal = null;
  sidebar?.dispose();
  sidebar = null;
  sftp?.dispose();
  sftp = null;
  store = null;
  settingsRoot.innerHTML = "";
  helpPage?.dispose();
  helpPage = null;
  settingsOpen = false;
  overlay.hidden = true;
  shell.classList.remove("overlay-open");
  leftRoot.innerHTML = "";
  rightRoot.innerHTML = "";
  workspaceRoot.innerHTML = "";
  specialRoot.hidden = true;
  specialRoot.innerHTML = "";
  recoveryPanel = null;
  liveStatuses = new Map();
}

async function initWorkspace(): Promise<void> {
  shell.classList.remove("mode-special");
  workspaceRoot.hidden = false;
  specialRoot.hidden = true;
  specialRoot.innerHTML = "";
  leftRoot.innerHTML = "";
  rightRoot.innerHTML = "";
  workspaceRoot.innerHTML = "";

  [hosts, groups] = await Promise.all([
    listHosts().catch(() => [] as HostView[]),
    listGroups().catch(() => [] as GroupView[]),
  ]);
  store = new WorkspaceStore(window.localStorage, new Set(hosts.map((host) => host.id)));
  // C35：启动不恢复上次打开的主机标签，始终从欢迎页开始（不显示服务器 IP 标签）。
  store.resetOpenWorkspaces();
  // C35：启动时左右导航栏都展开；发起 SSH 连接后由 onConnectStarted 自动收起。
  store.setLeftCollapsed(false);
  store.setRightCollapsed(false);
  leftRoot.classList.remove("collapsed");
  rightRoot.classList.remove("collapsed");
  store.subscribe(syncBottomToggles);
  syncBottomToggles();

  sidebar = new HostSidebar(leftRoot, store, {
    onDataChanged: async () => {
      await loadData();
    },
    onConnectHost: (hostId) => {
      terminal?.autoConnectHost(hostId);
    },
    onHostCreated: (hostId, credentials) => {
      terminal?.autoConnectHost(hostId, credentials);
    },
    onHostsRemoved: (ids) => {
      for (const hostId of ids) {
        terminal?.disposeHost(hostId);
        sftp?.removeHost(hostId);
      }
      const remaining = new Set(hosts.filter((host) => !ids.includes(host.id)).map((host) => host.id));
      store?.prune(remaining);
    },
    onOpenSettings: openSettings,
  });

  terminal = new TerminalPage(workspaceRoot, store, () => hosts, {
    onLiveStatusesChanged: (statuses) => {
      liveStatuses = statuses;
      sidebar?.setLiveStatuses(statuses);
    },
    onRequestSftp: (hostId) => {
      void sftp?.requestConnectForHost(hostId);
    },
    onRequestNewHost: () => {
      sidebar?.openNewHostForm(null);
    },
    onOpenSettings: openSettings,
    onHostsChanged: () => {
      void loadData();
    },
    onConnectStarted: () => {
      // 参考 sshyard：发起连接即回收左右导航栏，终端占满全宽。
      store?.setLeftCollapsed(true);
      store?.setRightCollapsed(true);
    },
  });
  await terminal.init();
  await terminal.setHosts(hosts);
  sftp = new SftpSidebar(rightRoot, store, () => hosts, {
    onOpenLogs: () => void openLogViewer(),
    onAfterRender: () => {
      terminal?.mountToolbarIntoRightSidebar();
    },
  });
  await sftp.init();
  sftp.setHosts(hosts);
  terminal.mountToolbarIntoRightSidebar();
  sidebar.setData(hosts, groups);
  sidebar.setLiveStatuses(liveStatuses);
}

// ---------------------------------------------------------------- 特殊状态（启动失败/环境不支持/数据库恢复）

function showSpecial(className: string, html: string): void {
  shell.classList.add("mode-special", className);
  workspaceRoot.hidden = true;
  specialRoot.hidden = false;
  specialRoot.innerHTML = html;
}

function renderBootFailure(): void {
  showSpecial(
    "mode-boot-failure",
    `
      <section class="special-panel env-blocked" role="alert">
        <h2>核心启动失败</h2>
        <p>无法读取应用启动状态。请重试；若问题持续，请查看本地错误日志或重新安装应用。</p>
        <div class="special-actions">
          <button type="button" class="btn btn-primary" id="boot-retry">重试</button>
          <button type="button" class="btn btn-ghost" id="boot-logs">查看本地错误日志</button>
        </div>
      </section>`,
  );
  app.querySelector<HTMLButtonElement>("#boot-retry")?.addEventListener("click", () => {
    void reboot();
  });
  app.querySelector<HTMLButtonElement>("#boot-logs")?.addEventListener("click", () => {
    void openLogViewer();
  });
}

function renderEnvironmentBlocked(): void {
  const env = startup!.environment;
  showSpecial(
    "mode-env-blocked",
    `
      <section class="special-panel env-blocked" role="alert" aria-labelledby="env-blocked-title">
        <h2 id="env-blocked-title">当前环境不支持核心连接功能</h2>
        <p class="env-blocked-reason">${escapeHtml(env.reason ?? "当前操作系统、架构或运行环境不在支持范围内。")}</p>
        <p>当前环境：${escapeHtml(env.os)} ${escapeHtml(env.osVersion)}（${escapeHtml(env.arch)}）</p>
        <p>最低要求（候选，待确认）：${escapeHtml(env.minimumOs)}</p>
        <p>应用不会自动安装系统运行时或自动提权；请在系统设置中完成授权或升级系统后重试。</p>
        <div class="special-actions">
          <button type="button" class="btn btn-primary" id="env-retry">重试检查</button>
          <button type="button" class="btn btn-ghost" id="env-logs">查看本地错误日志</button>
        </div>
      </section>`,
  );
  app.querySelector<HTMLButtonElement>("#env-retry")?.addEventListener("click", () => {
    void reboot();
  });
  app.querySelector<HTMLButtonElement>("#env-logs")?.addEventListener("click", () => {
    void openLogViewer();
  });
}

function renderRecoveryOnly(): void {
  showSpecial(
    "mode-recovery",
    `
      <div class="recovery-wrap">
        <div id="recovery-root"></div>
        <section class="special-panel recovery-placeholder" aria-label="数据库恢复">
          <h2>本地数据库暂不可用</h2>
          <p>系统已保留原始数据库文件，未自动重建或覆盖。请在上方恢复面板中选择“检查数据库”“从备份恢复”或“重试”。</p>
        </section>
      </div>`,
  );
  const root = app.querySelector<HTMLElement>("#recovery-root");
  if (root && startup) {
    recoveryPanel = new RecoveryPanel(root, {
      onDatabaseRecovered: () => {
        void reboot();
      },
    });
    void recoveryPanel.init(startup);
  }
}

async function showSpecialState(): Promise<void> {
  disposeWorkspace();
  if (!startup) {
    renderBootFailure();
    return;
  }
  if (!startup.environment.supported) {
    renderEnvironmentBlocked();
    return;
  }
  if (!startup.db.available) {
    renderRecoveryOnly();
    return;
  }
  await initWorkspace();
}

/** 重新读取启动状态并重建工作区（恢复/预检重试/数据变更后）。 */
async function reboot(): Promise<void> {
  disposeWorkspace();
  startup = await startupStatus().catch(() => null);
  if (!appInfoData) appInfoData = await appInfo().catch(() => null);
  await showSpecialState();
}

// ---------------------------------------------------------------- 启动

async function bootstrap(): Promise<void> {
  initThemeControl();
  startup = await startupStatus().catch(() => null);
  appInfoData = await appInfo().catch(() => null);
  await showSpecialState();
}

void bootstrap();
