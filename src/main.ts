//! 应用入口：主机列表页、终端页、SFTP 页、帮助/关于页与恢复面板之间切换。
//! 页面组件不直接使用 invoke/listen（PROJECT_STRUCTURE §4）；应用级 IPC 集中在
//! `services/tauri_api/app.ts`，主题偏好由 `stores/theme.ts` 管理。
//!
//! 阶段 9 新增：
//! - 启动时读取 `startup_status`：环境预检不通过时阻止核心连接并说明原因
//!   （RT-13-02/08）；数据库不可用时只展示恢复面板（RT-11-16）；异常退出
//!   或未完成 SFTP 传输时在顶部提示（RT-11-14/15）。
//! - 顶栏导航：主机 / 帮助与关于；主题选择（跟随系统/浅色/深色，RT-09-04）。
//! - 帮助页提供离线帮助、快捷键、手动检查更新、关于与数据/卸载说明
//!   （RT-12-07/10/11/12、RT-11-23）。

import "./styles.css";
import { HostListPage } from "./pages/hosts/hostListPage";
import { HelpPage } from "./pages/help/helpPage";
import { RecoveryPanel } from "./pages/recovery/recoveryPanel";
import { openLogViewer } from "./pages/recovery/logViewer";
import { SftpPage } from "./pages/sftp/sftpPage";
import { TerminalPage } from "./pages/terminal/terminalPage";
import {
  appInfo,
  startupStatus,
  type AppInfo,
  type StartupStatus,
} from "./services/tauri_api/app";
import { listHosts, type HostView } from "./services/tauri_api/hosts";
import { initTheme, type ThemeController, type ThemePreference } from "./stores/theme";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) {
  throw new Error("root container #app not found");
}

app.innerHTML = `
  <header class="app-header">
    <h1>Auronex Remote Access Studio</h1>
    <nav class="app-nav" aria-label="主导航">
      <button id="nav-hosts" type="button">主机</button>
      <button id="nav-help" type="button">帮助与关于</button>
    </nav>
    <label class="theme-picker">主题
      <select id="theme-select" aria-label="主题">
        <option value="system">跟随系统</option>
        <option value="light">浅色</option>
        <option value="dark">深色</option>
      </select>
    </label>
  </header>
  <div id="recovery-root"></div>
  <main id="page-root"></main>
  <p id="app-status" class="app-status" role="status" aria-live="polite"></p>
`;

const recoveryRoot = app.querySelector<HTMLDivElement>("#recovery-root")!;
const pageRoot = app.querySelector<HTMLElement>("#page-root")!;
const statusRegion = app.querySelector<HTMLParagraphElement>("#app-status")!;
const navHosts = app.querySelector<HTMLButtonElement>("#nav-hosts")!;
const navHelp = app.querySelector<HTMLButtonElement>("#nav-help")!;
const themeSelect = app.querySelector<HTMLSelectElement>("#theme-select")!;

let hostView: HostView[] = [];
let hostListPage: HostListPage | null = null;
let terminalPage: TerminalPage | null = null;
let sftpPage: SftpPage | null = null;
let helpPage: HelpPage | null = null;
let recoveryPanel: RecoveryPanel | null = null;
let appInfoData: AppInfo | null = null;
let startup: StartupStatus | null = null;

let theme: ThemeController | null = null;

function announce(message: string): void {
  statusRegion.textContent = message;
}

function disposePageViews(): void {
  terminalPage?.dispose();
  terminalPage = null;
  sftpPage?.dispose();
  sftpPage = null;
  hostListPage = null;
  helpPage?.dispose();
  helpPage = null;
  pageRoot.innerHTML = "";
}

/** 导航当前页语义（颜色之外的状态提示，RT-09-06）。 */
function setNavCurrent(view: "hosts" | "help" | null): void {
  if (view === "hosts") navHosts.setAttribute("aria-current", "page");
  else navHosts.removeAttribute("aria-current");
  if (view === "help") navHelp.setAttribute("aria-current", "page");
  else navHelp.removeAttribute("aria-current");
}

async function refreshHosts(): Promise<HostView[]> {
  try {
    hostView = await listHosts();
  } catch {
    hostView = [];
  }
  terminalPage?.setHosts(hostView);
  return hostView;
}

function renderRecoveryPanel(): void {
  recoveryPanel?.dispose();
  recoveryPanel = null;
  recoveryRoot.innerHTML = "";
  if (!startup) return;
  recoveryPanel = new RecoveryPanel(recoveryRoot, {
    onDatabaseRecovered: () => {
      void reloadAll();
    },
  });
  void recoveryPanel.init(startup);
}

/** 环境不支持时阻止核心连接功能并说明原因（RT-13-02/08）。 */
function renderEnvironmentBlocked(): void {
  if (!startup) return;
  const env = startup.environment;
  pageRoot.innerHTML = `
    <section class="env-blocked" role="alert" aria-labelledby="env-blocked-title">
      <h2 id="env-blocked-title">当前环境不支持核心连接功能</h2>
      <p class="env-blocked-reason">${escapeHtml(env.reason ?? "当前操作系统、架构或运行环境不在支持范围内。")}</p>
      <p>当前环境：${escapeHtml(env.os)} ${escapeHtml(env.osVersion)}（${escapeHtml(env.arch)}）</p>
      <p>最低要求（候选，待确认）：${escapeHtml(env.minimumOs)}</p>
      <p>应用不会自动安装系统运行时或自动提权；请在系统设置中完成授权或升级系统后重试。</p>
      <div class="env-blocked-actions">
        <button id="env-retry" type="button">重试检查</button>
        <button id="env-logs" type="button">查看本地错误日志</button>
      </div>
    </section>
  `;
  pageRoot.querySelector<HTMLButtonElement>("#env-retry")?.addEventListener("click", () => {
    void reloadAll();
  });
  pageRoot.querySelector<HTMLButtonElement>("#env-logs")?.addEventListener("click", () => {
    void openLogViewer();
  });
}

/** 数据库不可用：只显示恢复面板（由恢复面板提供检查/恢复/重试），不展示主机列表。 */
function renderRecoveryOnly(): void {
  pageRoot.innerHTML = `
    <section class="recovery-placeholder" aria-label="数据库恢复">
      <h2>本地数据库暂不可用</h2>
      <p>系统已保留原始数据库文件，未自动重建或覆盖。请在上方恢复面板中选择"检查数据库""从备份恢复"或"重试"。</p>
    </section>
  `;
}

function showBlocked(): void {
  disposePageViews();
  // 环境阻断页不属于主机/帮助任一导航项：清除当前页标记。
  setNavCurrent(null);
  renderEnvironmentBlocked();
}

function showHostList(): void {
  if (!startup) return;
  if (!startup.environment.supported) {
    showBlocked();
    return;
  }
  if (!startup.db.available) {
    disposePageViews();
    setNavCurrent(null);
    renderRecoveryOnly();
    return;
  }
  terminalPage?.dispose();
  terminalPage = null;
  sftpPage?.dispose();
  sftpPage = null;
  hostListPage = null;
  helpPage?.dispose();
  helpPage = null;
  pageRoot.innerHTML = "";
  setNavCurrent("hosts");
  hostListPage = new HostListPage(pageRoot, {
    onConnect: (host) => showTerminal(host),
    onSftp: (host) => showSftp(host, window.prompt("输入主机密码（SFTP）") ?? ""),
    onHostsChanged: (view) => {
      hostView = view;
      terminalPage?.setHosts(view);
    },
  });
  void hostListPage.init();
}

function showHelp(): void {
  if (!startup || !appInfoData) return;
  terminalPage?.dispose();
  terminalPage = null;
  sftpPage?.dispose();
  sftpPage = null;
  hostListPage = null;
  helpPage?.dispose();
  helpPage = null;
  pageRoot.innerHTML = "";
  setNavCurrent("help");
  helpPage = new HelpPage(pageRoot, {
    appInfo: appInfoData,
    startup,
    onBack: () => {
      showHostList();
    },
    onDataChanged: () => {
      void reloadAll();
    },
  });
  void helpPage.init();
}

function showSftp(host: HostView, password: string): void {
  if (!startup?.environment.supported) {
    showBlocked();
    return;
  }
  hostListPage = null;
  helpPage?.dispose();
  helpPage = null;
  pageRoot.innerHTML = "";
  terminalPage?.dispose();
  terminalPage = null;
  sftpPage?.dispose();
  sftpPage = new SftpPage(pageRoot, host, () => {
    sftpPage?.dispose();
    sftpPage = null;
    void refreshHosts().then(() => showHostList());
  });
  setNavCurrent(null);
  void sftpPage.init(password);
}

function showTerminal(host: HostView): void {
  if (!startup?.environment.supported) {
    showBlocked();
    return;
  }
  hostListPage = null;
  helpPage?.dispose();
  helpPage = null;
  pageRoot.innerHTML = "";
  sftpPage?.dispose();
  sftpPage = null;
  terminalPage = new TerminalPage(pageRoot, hostView, () => {
    // 关闭最后一个终端标签回到主机列表，应用不退出（RT-07-03）。
    void refreshHosts().then(() => showHostList());
  });
  setNavCurrent(null);
  void terminalPage.init().then(() => terminalPage?.openConnectDialog(host));
}

/** 重新读取启动状态与关于信息，并刷新恢复面板与当前视图。 */
async function reloadAll(): Promise<void> {
  try {
    startup = await startupStatus();
  } catch {
    announce("无法读取启动状态，请重试");
    return;
  }
  if (!appInfoData) {
    appInfoData = await appInfo().catch(() => null);
  }
  renderRecoveryPanel();
  if (!startup.environment.supported) {
    showBlocked();
    return;
  }
  if (!startup.db.available) {
    disposePageViews();
    setNavCurrent(null);
    renderRecoveryOnly();
    return;
  }
  await refreshHosts();
  // 数据变更（备份恢复/删除）后回到主机列表；环境阻断与数据库不可用已在上面处理。
  showHostList();
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function initThemeControl(): void {
  // 存储或 matchMedia 不可用时静默降级：主题不应阻止应用启动。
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
    const next = themeSelect.value as ThemePreference;
    theme?.setPreference(next);
  });
}

navHosts.addEventListener("click", () => {
  showHostList();
});
navHelp.addEventListener("click", () => {
  showHelp();
});

async function bootstrap(): Promise<void> {
  initThemeControl();
  startup = await startupStatus().catch(() => null);
  appInfoData = await appInfo().catch(() => null);
  if (!startup) {
    pageRoot.innerHTML = `
      <section class="env-blocked" role="alert">
        <h2>核心启动失败</h2>
        <p>无法读取应用启动状态。请重试；若问题持续，请查看本地错误日志或重新安装应用。</p>
        <button id="boot-retry" type="button">重试</button>
      </section>
    `;
    pageRoot.querySelector<HTMLButtonElement>("#boot-retry")?.addEventListener("click", () => {
      void reloadAll();
    });
    return;
  }
  renderRecoveryPanel();
  if (!startup.environment.supported) {
    showBlocked();
    return;
  }
  if (!startup.db.available) {
    disposePageViews();
    renderRecoveryOnly();
    return;
  }
  await refreshHosts();
  showHostList();
}

void bootstrap();
