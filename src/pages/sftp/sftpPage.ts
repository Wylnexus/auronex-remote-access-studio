//! 右侧 SFTP 文件导航栏（三栏布局 · 右栏）：
//! 顶部标题/当前主机/折叠 + 上传/下载/刷新；远程路径面包屑（含“上一级”）；
//! 当前目录文件列表（名称/类型/大小/修改时间）；新建文件夹/重命名/删除；
//! 传输任务列表与取消；可独立折叠为窄边缘按钮。
//!
//! 每个主机的 SFTP 会话独立保存（sessionId/路径/选择/任务）；
//! 密码仅用于 sftp_connect 调用，不写日志；用户明确保存的密码从本机加密文件复用。所有 IPC 经 services/tauri_api/sftp.ts。

import { icon } from "../../components/icons";
import { cssEscape, escapeAttr, escapeHtml } from "../../components/html";
import { baseName, joinRemote, normalizeRemotePath } from "../../stores/sftpPath";
import { confirmAction, promptText } from "../../components/uiDialog";
import { openMenu } from "../../components/menu";
import {
  listenSftpEvents,
  sftpCancelTask,
  sftpConnect,
  sftpDelete,
  sftpDownload,
  sftpListDir,
  sftpMkdir,
  sftpPump,
  sftpRename,
  sftpTasks,
  sftpUpload,
  sftpUploadBytes,
  type SftpEntry,
  type SftpProgressEvent,
  type SftpTask,
} from "../../services/tauri_api/sftp";
import type { HostView } from "../../services/tauri_api/hosts";
import { listenFileDrops, type FileDropEvent } from "../../services/tauri_api/dnd";
import { sshCurrentDir } from "../../services/tauri_api/ssh";
import { activeSshSessionForHost, hostMetricsMonitor } from "../../stores/hostMetrics";
import { showTopRightNotice } from "../../components/notices";
import { renderMetricsPanelHtml } from "../../components/metricsView";
import { displayHostAddress } from "../../stores/sidebarTree";
import { planDroppedUploads, pointInRect, toCssPoint } from "../../stores/sftpDrop";
import { openLogViewer } from "../recovery/logViewer";
import type { WorkspaceStore } from "../../stores/workspaceStore";

export interface SftpSidebarCallbacks {
  onOpenLogs?: () => void;
  /** 右侧栏每次重绘后回调：用于把终端工具栏/连接状态挂载到 #right-term-tools。 */
  onAfterRender?: () => void;
}

interface HostSftpState {
  sessionId: string | null;
  currentPath: string;
  entries: SftpEntry[];
  selectedName: string | null;
  tasks: SftpTask[];
  loading: boolean;
  stale: boolean;
  connecting: boolean;
  showHidden: boolean;
  statusText: string;
  statusKind: "info" | "error";
}

function newHostState(): HostSftpState {
  return {
    sessionId: null,
    currentPath: "/",
    entries: [],
    selectedName: null,
    tasks: [],
    loading: false,
    stale: false,
    connecting: false,
    showHidden: true,
    statusText: "",
    statusKind: "info",
  };
}

const TASK_STATUS_LABEL: Record<string, string> = {
  queued: "排队中",
  running: "传输中",
  completed: "已完成",
  failed: "失败",
  cancelled: "已取消",
  interrupted: "已中断",
  unknown: "结果未知",
  integrity_failed: "校验失败",
};

export class SftpSidebar {
  private readonly root: HTMLElement;
  private readonly store: WorkspaceStore;
  private readonly getHosts: () => HostView[];
  private readonly callbacks: SftpSidebarCallbacks;
  private readonly states = new Map<string, HostSftpState>();
  private unlisten: (() => void) | null = null;
  private unlistenDrops: (() => void) | null = null;
  private unsubscribe: (() => void) | null = null;
  private disposed = false;
  private lastCollapsed: boolean | null = null;
  private lastActiveHost: string | null | undefined = undefined;
  private dropOverlayVisible = false;
  private dropOverlayPath = "/";
  private dropOverlayConnected = false;
  private dropOverlayHasHost = false;
  /** 最近一次拖拽是否落在右侧 SFTP 面板内（决定目标目录取 SFTP 当前路径或终端 cwd）。 */
  private dropOverPanel = false;
  /** 防止原生拖拽与 DOM 拖拽对同一释放重复上传。 */
  private lastDropHandledAt = 0;
  private unsubscribeMetrics: (() => void) | null = null;
  private documentDropBound = false;

  constructor(
    root: HTMLElement,
    store: WorkspaceStore,
    getHosts: () => HostView[],
    callbacks: SftpSidebarCallbacks = {},
  ) {
    this.root = root;
    this.store = store;
    this.getHosts = getHosts;
    this.callbacks = callbacks;
    this.bindEvents();
    this.unsubscribe = store.subscribe(() => this.handleStoreChange());
  }

  async init(): Promise<void> {
    this.unlisten = await listenSftpEvents((event) => this.handleSftpEvent(event));
    this.unlistenDrops = await listenFileDrops((event) => this.handleFileDropEvent(event));
    this.bindDocumentDrop();
    this.unsubscribeMetrics = hostMetricsMonitor.subscribe(() => this.renderMetricsPanel());
    this.render();
    void this.loadTasks();
  }

  dispose(): void {
    this.disposed = true;
    if (this.documentDropBound) {
      document.removeEventListener("dragover", this.boundDragOver);
      document.removeEventListener("dragenter", this.boundDragOver);
      document.removeEventListener("dragleave", this.boundDragLeave);
      document.removeEventListener("drop", this.boundDrop);
      this.documentDropBound = false;
    }
    this.unlisten?.();
    this.unlisten = null;
    this.unlistenDrops?.();
    this.unlistenDrops = null;
    this.unsubscribeMetrics?.();
    this.unsubscribeMetrics = null;
    this.unsubscribe?.();
    this.unsubscribe = null;
    this.root.innerHTML = "";
  }

  setHosts(hosts: HostView[]): void {
    this.applyHosts(hosts);
    this.render();
  }

  private hostsCache: HostView[] = [];

  private applyHosts(hosts: HostView[]): void {
    this.hostsCache = hosts;
  }

  private host(hostId: string): HostView | undefined {
    return (this.hostsCache.length > 0 ? this.hostsCache : this.getHosts()).find(
      (entry) => entry.id === hostId,
    );
  }

  /** 选中主机切换/右侧折叠变化时刷新（保留各主机 SFTP 会话缓存）。 */
  private handleStoreChange(): void {
    if (this.disposed) return;
    const ws = this.store.get();
    const collapsed = ws.rightCollapsed;
    const activeHost = ws.activeHostId;
    if (collapsed !== this.lastCollapsed || activeHost !== this.lastActiveHost) {
      this.lastCollapsed = collapsed;
      this.lastActiveHost = activeHost;
      this.render();
    }
  }

  /** 主机被删除：清理该主机的 SFTP 状态缓存。 */
  removeHost(hostId: string): void {
    this.states.delete(hostId);
    if (this.store.get().activeHostId === hostId) this.render();
  }

  private activeHostId(): string | null {
    return this.store.get().activeHostId;
  }

  private stateFor(hostId: string): HostSftpState {
    let state = this.states.get(hostId);
    if (!state) {
      state = newHostState();
      this.states.set(hostId, state);
    }
    return state;
  }

  /** 请求为指定主机连接 SFTP：展开右栏；已连接则刷新；有已保存密码先自动连接。 */
  async requestConnectForHost(hostId: string): Promise<void> {
    this.store.setRightCollapsed(false);
    const state = this.stateFor(hostId);
    if (state.sessionId) {
      await this.reloadDir(hostId, state.currentPath);
      return;
    }
    if (state.connecting) return;
    const host = this.host(hostId);
    if (!host) return;
    let savedError = "";
    if (host.hasSavedPassword) {
      state.connecting = true;
      state.statusKind = "info";
      state.statusText = "正在使用已保存的密码连接 SFTP…";
      this.renderPanel();
      try {
        const sessionId = await sftpConnect(hostId, "", true);
        state.sessionId = sessionId;
        state.connecting = false;
        state.statusText = "SFTP 已连接";
        state.statusKind = "info";
        await this.initialLoad(hostId, host);
        void this.loadTasks();
        void this.pumpTasks();
        return;
      } catch (error) {
        state.connecting = false;
        state.statusKind = "info";
        state.statusText = "已保存密码连接失败，请重新输入主机密码";
        savedError = describeError(error);
        this.renderPanel();
      }
    }
    const password = await promptText({
      title: "连接 SFTP",
      label: `主机密码（${host.username}@${displayHostAddress(host.address)}）`,
      password: true,
      placeholder: "输入主机密码",
      confirmLabel: "连接 SFTP",
      hint: `${savedError ? `已保存密码连接失败（${savedError}）。` : ""}SFTP 当前仅支持主机密码认证；密码仅用于本次连接、不写日志（SSH 连接中保存的密码会优先使用）。`,
      validate: (value) => (value.length === 0 ? "请输入主机密码" : null),
    });
    if (password === null) {
      if (savedError) {
        state.statusKind = "error";
        state.statusText = `SFTP 连接失败：${savedError}`;
        this.renderPanel();
      }
      return;
    }
    state.connecting = true;
    state.statusKind = "info";
    state.statusText = "正在连接 SFTP…";
    this.renderPanel();
    try {
      const sessionId = await sftpConnect(hostId, password);
      state.sessionId = sessionId;
      state.connecting = false;
      state.statusText = "SFTP 已连接";
      state.statusKind = "info";
      await this.initialLoad(hostId, host);
      void this.loadTasks();
      void this.pumpTasks();
    } catch (error) {
      state.connecting = false;
      state.statusKind = "error";
      state.statusText = `SFTP 连接失败：${describeError(error)}`;
      this.renderPanel();
    }
  }

  private async initialLoad(hostId: string, host: HostView): Promise<void> {
    const state = this.stateFor(hostId);
    let current = "/";
    // 优先进入 /home/<username>（如存在）；失败则停留在根目录。
    const username = host.username.trim();
    if (username && username !== "/" && !username.includes("/")) {
      try {
        const homePath = `/home/${username}`;
        const probe = await sftpListDir(state.sessionId!, homePath, state.showHidden);
        current = normalizeRemotePath(probe.currentPath || homePath);
      } catch {
        // 无 /home/<username>（如 root 或自定义目录）：保留根目录。
        current = "/";
      }
    }
    const listing = await sftpListDir(state.sessionId!, current, state.showHidden);
    state.currentPath = normalizeRemotePath(listing.currentPath || current);
    state.entries = listing.entries;
    state.stale = listing.stale;
    state.selectedName = null;
    state.statusText = `已连接 · ${state.currentPath}/`;
    state.statusKind = "info";
    this.renderPanel();
  }

  private async reloadDir(hostId: string, path: string, keepSelection = false): Promise<void> {
    const state = this.stateFor(hostId);
    if (!state.sessionId) return;
    state.loading = true;
    try {
      const listing = await sftpListDir(state.sessionId, path, state.showHidden);
      const normalized = normalizeRemotePath(listing.currentPath || path);
      state.currentPath = normalized;
      state.entries = listing.entries;
      state.stale = listing.stale;
      if (!keepSelection) state.selectedName = null;
      else if (
        state.selectedName &&
        !listing.entries.some((entry) => entry.name === state.selectedName)
      ) {
        state.selectedName = null;
      }
      state.statusKind = "info";
      state.statusText = state.stale ? "目录已过期，请刷新" : `当前目录：${normalized}/`;
    } catch (error) {
      state.statusKind = "error";
      state.statusText = `读取目录失败：${describeError(error)}`;
    } finally {
      state.loading = false;
      this.renderPanel();
    }
  }

  private activeHostAndState(): { hostId: string | null; state: HostSftpState | null } {
    const hostId = this.activeHostId();
    if (!hostId) return { hostId: null, state: null };
    return { hostId, state: this.stateFor(hostId) };
  }

  // ---------------------------------------------------------------- 渲染

  private render(): void {
    this.root.classList.toggle("collapsed", this.store.get().rightCollapsed);
    if (this.store.get().rightCollapsed) {
      this.renderRail();
    } else {
      this.renderPanel();
    }
    this.callbacks.onAfterRender?.();
    this.renderMetricsPanel();
  }

  private renderRail(): void {
    const { hostId, state } = this.activeHostAndState();
    const connected = Boolean(state?.sessionId);
    const host = hostId ? this.host(hostId) : undefined;
    this.root.innerHTML = `
      <div class="sftp-rail">
        <button type="button" class="rail-btn" data-sftp-action="expand" title="展开 SFTP 文件栏" aria-label="展开 SFTP 文件栏">${icon("chevronsLeft", 16)}</button>
        <div id="right-term-tools" class="right-term-tools term-actions" role="toolbar" aria-label="终端工具栏" hidden></div>
        <button type="button" class="rail-btn ${connected ? "active" : ""}" data-sftp-action="expand" title="SFTP 文件${host ? ` · ${escapeAttr(displayHostAddress(host.address))}` : ""}" aria-label="展开 SFTP 文件栏">${icon("folderOpen", 17)}</button>
        <span class="sftp-rail-dot ${connected ? "connected" : ""}" title="${connected ? "SFTP 已连接" : "SFTP 未连接"}"></span>
      </div>`;
  }

  private renderPanel(): void {
    const { hostId, state } = this.activeHostAndState();
    const host = hostId ? this.host(hostId) : undefined;
    const address = host ? displayHostAddress(host.address) : "";
    const head = `
      <header class="sftp-head">
        <span class="sftp-title-icon" aria-hidden="true">${icon("folderOpen", 17)}</span>
        <div class="sftp-title-wrap">
          <h2 class="sftp-title">SFTP 文件</h2>
          <span class="sftp-host" title="${escapeAttr(host ? `${address}（${host.username}@${host.address}:${host.port}）` : "未选择主机")}">${escapeHtml(address || "未选择主机")}</span>
        </div>
        <button type="button" class="icon-btn" data-sftp-action="collapse" title="折叠 SFTP 文件栏" aria-label="折叠 SFTP 文件栏">${icon("chevronsRight", 16)}</button>
      </header>`;
    const terminalTools = `<div id="right-term-tools" class="right-term-tools term-actions" role="toolbar" aria-label="终端工具栏" hidden></div>`;

    if (!hostId || !host) {
      this.root.innerHTML = `
        <div class="sftp-inner">
          ${head}
          ${terminalTools}
          <div class="sftp-empty">
            <span class="sftp-empty-icon">${icon("folderOpen", 28)}</span>
            <p>尚未选择主机</p>
            <span>从左侧选择主机并连接后，可在此查看远程目录与文件。</span>
          </div>
          <p id="sftp-status" class="sftp-status" role="status" aria-live="polite"></p>
          ${this.dropOverlayHtml()}
        </div>`;
      return;
    }

    const connected = Boolean(state?.sessionId);
    const toolbar = `
      <div class="sftp-toolbar" role="toolbar" aria-label="SFTP 工具栏">
        <button type="button" class="sftp-tool" data-sftp-action="upload" title="上传文件到当前目录" ${connected ? "" : "disabled"}>${icon("upload", 14)}<span>上传</span></button>
        <button type="button" class="sftp-tool" data-sftp-action="download" title="下载所选文件" ${connected ? "" : "disabled"}>${icon("download", 14)}<span>下载</span></button>
        <button type="button" class="sftp-tool" data-sftp-action="refresh" title="刷新当前目录" ${connected ? "" : "disabled"}>${icon("refresh", 14)}<span>刷新</span></button>
        <span class="sftp-toolbar-spacer"></span>
        <button type="button" class="icon-btn sm" data-sftp-action="toggle-hidden" title="${state?.showHidden ? "隐藏以 . 开头的文件" : "显示隐藏文件"}" aria-label="切换隐藏文件" ${connected ? "" : "disabled"}>${icon(state?.showHidden ? "eye" : "eyeOff", 14)}</button>
      </div>`;

    if (!state || !connected) {
      this.root.innerHTML = `
        <div class="sftp-inner">
          ${head}
          ${terminalTools}
          ${toolbar}
          <div class="sftp-path"><span class="sftp-path-text">/</span></div>
          <div class="sftp-empty">
            <span class="sftp-empty-icon">${icon("sftp", 28)}</span>
            <p>尚未连接 SFTP</p>
            <span>${state?.connecting ? "正在连接 SFTP…" : `点击下方按钮，输入 ${escapeHtml(host.username)}@${escapeHtml(address)} 的主机密码连接。`}</span>
            ${state?.connecting ? "" : `<button type="button" class="btn btn-accent btn-sm" data-sftp-action="connect">${icon("link", 14)} 连接 SFTP</button>`}
            <p class="sftp-empty-note">SFTP 当前仅支持主机密码认证；密码仅用于本次连接、不写日志。</p>
          </div>
          <p id="sftp-status" class="sftp-status" role="status" aria-live="polite"></p>
          ${this.dropOverlayHtml()}
        </div>`;
      this.renderStatusArea();
      return;
    }

    const tasks = state.tasks.filter((task) => task.hostId === hostId);
    this.root.innerHTML = `
      <div class="sftp-inner">
        ${head}
        ${terminalTools}
        ${toolbar}
        ${this.renderPathBar(state)}
        ${renderMetricsPanelHtml(hostMetricsMonitor.current())}
        <div class="sftp-files-head" aria-hidden="true">
          <span>名称</span><span>类型</span><span>大小</span><span>时间</span>
        </div>
        <div class="sftp-files" id="sftp-files" role="listbox" aria-label="${escapeAttr(state.currentPath)} 文件列表">${this.renderFileRows(hostId, state)}</div>
        <div class="sftp-file-actions">
          <button type="button" class="btn btn-ghost btn-sm" data-sftp-action="mkdir">${icon("plus", 13)} 新建文件夹</button>
          <button type="button" class="btn btn-ghost btn-sm" data-sftp-action="rename" ${state.selectedName ? "" : "disabled"}>${icon("edit", 13)} 重命名</button>
          <button type="button" class="btn btn-ghost btn-sm danger" data-sftp-action="delete" ${state.selectedName ? "" : "disabled"}>${icon("trash", 13)} 删除</button>
        </div>
        ${tasks.length > 0 ? this.renderTasks(tasks) : ""}
        <p id="sftp-status" class="sftp-status" role="status" aria-live="polite"></p>
        ${this.dropOverlayHtml()}
      </div>`;
    this.renderStatusArea();
  }

  /** 仅更新右栏资源监控框，避免轮询重绘整个文件列表/丢焦点。 */
  private renderMetricsPanel(): void {
    const existing = this.root.querySelector<HTMLElement>("#sftp-metrics");
    if (!existing) return;
    const template = document.createElement("div");
    template.innerHTML = renderMetricsPanelHtml(hostMetricsMonitor.current());
    const next = template.firstElementChild;
    if (next) existing.replaceWith(next);
  }

  private renderPathBar(state: HostSftpState): string {
    const path = state.currentPath;
    const segments = path.split("/").filter(Boolean);
    const buttons: string[] = [
      `<button type="button" class="crumb" data-path="/" title="/">/</button>`,
    ];
    let accumulated = "";
    segments.forEach((segment, index) => {
      accumulated += `/${segment}`;
      buttons.push(
        `<span class="crumb-sep" aria-hidden="true">/</span><button type="button" class="crumb" data-path="${escapeAttr(accumulated)}" title="${escapeAttr(accumulated)}">${escapeHtml(segment)}</button>`,
      );
      void index;
    });
    const trailing = path === "/" ? "" : `<span class="path-trailing" aria-hidden="true">/</span>`;
    const parent =
      segments.length === 0 ? null : `/${segments.slice(0, -1).join("/")}`;
    const upButton = parent
      ? `<button type="button" class="sftp-up" data-path="${escapeAttr(parent)}" title="上一级：${escapeAttr(parent)}" aria-label="上一级目录">${icon("arrowUp", 13)}</button>`
      : `<button type="button" class="sftp-up" disabled title="已在根目录" aria-label="已在根目录">${icon("arrowUp", 13)}</button>`;
    return `
      <div class="sftp-path" aria-label="当前远程路径">
        ${upButton}
        <span class="sftp-path-icon" aria-hidden="true">${icon("folder", 14)}</span>
        <div class="sftp-breadcrumb">${buttons.join("")}${trailing}</div>
      </div>`;
  }

  private renderFileRows(hostId: string, state: HostSftpState): string {
    void hostId;
    if (state.loading && state.entries.length === 0) {
      return `<div class="files-empty">正在读取目录…</div>`;
    }
    if (state.entries.length === 0) {
      return `<div class="files-empty">${state.stale ? "目录已过期，请刷新" : "此目录为空"}</div>`;
    }
    return state.entries
      .map((entry) => {
        const selected = state.selectedName === entry.name;
        const iconName =
          entry.kind === "dir"
            ? "folder"
            : entry.kind === "symlink"
              ? "link"
              : "file";
        const typeLabel =
          entry.kind === "dir"
            ? "文件夹"
            : entry.kind === "file"
              ? "文件"
              : entry.kind === "symlink"
                ? "链接"
                : "其他";
        const sizeLabel =
          entry.kind === "dir" || entry.size === null ? "—" : formatSize(entry.size);
        return `
          <div class="file-row ${selected ? "selected" : ""} ${entry.kind === "dir" ? "is-dir" : ""}"
               role="option" aria-selected="${selected}" tabindex="0"
               data-file-name="${escapeAttr(entry.name)}" data-file-kind="${escapeAttr(entry.kind)}"
               title="${escapeAttr(entry.name)}">
            <span class="file-name-cell">
              <span class="file-icon ${entry.kind}">${icon(iconName, 14)}</span>
              <span class="file-name">${escapeHtml(entry.name)}</span>
            </span>
            <span class="file-type">${typeLabel}</span>
            <span class="file-size">${sizeLabel}</span>
            <span class="file-time">${formatMtime(entry.modifiedAt)}</span>
          </div>`;
      })
      .join("");
  }

  private renderTasks(tasks: SftpTask[]): string {
    return `
      <div class="sftp-tasks" aria-label="传输任务">
        <div class="sftp-tasks-head"><span>传输任务</span><span class="tasks-count">${tasks.length}</span></div>
        <div class="sftp-task-list" role="list">
          ${tasks
            .slice(-6)
            .reverse()
            .map((task) => {
              const running = task.status === "queued" || task.status === "running";
              const percent =
                task.total && task.total > 0
                  ? ` · ${Math.min(100, Math.round((task.transferred / task.total) * 100))}%`
                  : "";
              return `
                <div class="sftp-task" role="listitem" data-task-id="${escapeAttr(task.id)}">
                  <span class="task-kind">${task.kind === "upload" ? "↑" : task.kind === "download" ? "↓" : "•"} ${escapeHtml(baseName(task.remotePath))}</span>
                  <span class="task-status status-${escapeAttr(task.status)}">${TASK_STATUS_LABEL[task.status] ?? "未完成"}${percent}</span>
                  ${running ? `<button type="button" class="icon-btn sm" data-task-cancel="${escapeAttr(task.id)}" title="取消任务" aria-label="取消任务">${icon("close", 11)}</button>` : ""}
                </div>`;
            })
            .join("")}
        </div>
      </div>`;
  }

  private renderStatusArea(): void {
    const bar = this.root.querySelector<HTMLElement>("#sftp-status");
    if (!bar) return;
    const { state } = this.activeHostAndState();
    const text = state?.statusText ?? "";
    const kind = state?.statusKind ?? "info";
    if (!text) {
      bar.textContent = "";
      bar.className = "sftp-status";
      return;
    }
    bar.className = `sftp-status ${kind}`;
    if (kind === "error") {
      const span = document.createElement("span");
      span.className = "sftp-status-error";
      span.textContent = text;
      bar.replaceChildren(span, createLogLinkButton());
    } else {
      bar.textContent = text;
    }
  }

  private reportStatus(message: string): void {
    const { state } = this.activeHostAndState();
    if (state) {
      state.statusKind = "info";
      state.statusText = message;
    }
    this.renderStatusArea();
  }

  private reportError(message: string): void {
    const { state } = this.activeHostAndState();
    if (state) {
      state.statusKind = "error";
      state.statusText = message;
    }
    this.renderStatusArea();
  }

  // ---------------------------------------------------------------- 事件

  // ---------------------------------------------------------------- 拖拽上传

  /** 目录展示：根路径显示 `/`，其它路径显示 `/data/`（不产生 `//`）。 */
  private displayDir(path: string): string {
    const normalized = normalizeRemotePath(path);
    return normalized === "/" ? "/" : `${normalized}/`;
  }

  /** 拖拽目标目录：落在右栏时用 SFTP 当前路径；否则优先用终端 shell 当前目录。 */
  private dropTargetPath(): { path: string; connected: boolean } {
    const { state } = this.activeHostAndState();
    const sftpPath = state?.currentPath ?? "/";
    if (this.dropOverPanel || !state?.sessionId) {
      return { path: sftpPath, connected: Boolean(state?.sessionId) };
    }
    const cwd = hostMetricsMonitor.current().cwd;
    return { path: cwd && cwd.startsWith("/") ? cwd : sftpPath, connected: Boolean(state.sessionId) };
  }

  private dropOverlayInnerHtml(): string {
    const connected = this.dropOverlayConnected;
    const hasHost = this.dropOverlayHasHost;
    return `
      <span class="sftp-drop-icon">${icon("upload", 22)}</span>
      <p class="sftp-drop-title">${
        connected
          ? `释放以上传到 ${escapeHtml(this.displayDir(this.dropOverlayPath))}`
          : hasHost
            ? "释放后自动连接 SFTP 并上传到当前目录"
            : "请先选择一台 SSH 主机"
      }</p>
      <span class="sftp-drop-note">${
        connected
          ? "仅支持拖拽文件；同名项不会覆盖；文件夹暂不支持"
          : hasHost
            ? "未连接 SFTP 时会自动连接（有已保存密码直接用，否则弹出密码框）"
            : "从左侧选择主机后重新拖入文件"
      }</span>`;
  }

  private dropOverlayHtml(): string {
    return `<div class="sftp-drop-overlay" id="sftp-drop-overlay" ${this.dropOverlayVisible ? "" : "hidden"} aria-hidden="true">${this.dropOverlayInnerHtml()}</div>`;
  }

  private updateDropOverlay(): void {
    const element = this.root.querySelector<HTMLElement>("#sftp-drop-overlay");
    if (!element) return;
    element.hidden = !this.dropOverlayVisible;
    element.innerHTML = this.dropOverlayInnerHtml();
  }

  private isPointOverPanel(x: number | null, y: number | null): boolean {
    if (x === null || y === null) return false;
    const point = toCssPoint(x, y, window.devicePixelRatio || 1);
    const rect = this.root.getBoundingClientRect();
    return pointInRect(point.x, point.y, rect);
  }

  /**
   * 原生文件拖拽：WKWebView 的拖拽进入点可能在窗口任意位置，不能只按坐标
   * 命中右侧面板才接受（否则用户拖到面板时可能收不到 drop）。
   * 拖到终端标签/终端区域或右侧 SFTP 面板释放即上传到右栏当前路径；
   * 未连接时先自动连接 SFTP（有已保存密码直接用，否则弹出主机密码框），
   * 连接成功后上传到当前目录；右栏折叠时自动展开。
   */
  private handleFileDropEvent(event: FileDropEvent): void {
    const { hostId, state } = this.activeHostAndState();
    const host = hostId ? this.host(hostId) : undefined;
    const connected = Boolean(hostId && state?.sessionId);
    if (event.type === "leave") {
      this.dropOverlayVisible = false;
      this.updateDropOverlay();
      return;
    }
    if (event.type === "enter" || event.type === "over") {
      this.dropOverPanel = this.isPointOverPanel(event.x, event.y);
      const target = this.dropTargetPath();
      const nextPath = target.path;
      if (
        !this.dropOverlayVisible ||
        this.dropOverlayConnected !== target.connected ||
        this.dropOverlayHasHost !== Boolean(host) ||
        this.dropOverlayPath !== nextPath
      ) {
        this.dropOverlayVisible = true;
        this.dropOverlayConnected = target.connected;
        this.dropOverlayHasHost = Boolean(host);
        this.dropOverlayPath = nextPath;
        this.updateDropOverlay();
      }
      return;
    }
    // drop
    this.dropOverlayVisible = false;
    this.updateDropOverlay();
    if (!hostId || !host) {
      this.reportError("请先选择一台 SSH 主机，再拖拽文件上传");
      return;
    }
    const paths = event.paths ?? [];
    if (paths.length === 0) {
      this.reportStatus("未检测到可上传的本地文件（若从浏览器拖入，请改用 Finder 文件）");
      return;
    }
    if (!this.claimDrop()) return;
    void this.handleNativeDroppedUploadsAutoConnect(hostId, paths, this.dropOverPanel);
  }

  /** 两次拖拽通道去重（同一释放只处理一次）。 */
  private claimDrop(): boolean {
    const now = Date.now();
    if (now - this.lastDropHandledAt < 800) return false;
    this.lastDropHandledAt = now;
    return true;
  }

  /** 原生拖拽即上传：未连接先自动连接 SFTP，成功后上传到目标目录。 */
  private async handleNativeDroppedUploadsAutoConnect(
    hostId: string,
    paths: string[],
    overPanel: boolean,
  ): Promise<void> {
    const state = this.stateFor(hostId);
    if (!state.sessionId) {
      await this.requestConnectForHost(hostId);
      if (!this.stateFor(hostId).sessionId) {
        const msg = "SFTP 未连接，拖拽上传已取消";
        this.reportError(msg);
        showTopRightNotice(msg, "error");
        return;
      }
    }
    const targetPath = await this.resolveDropDir(hostId, overPanel);
    if (this.store.get().rightCollapsed) this.store.setRightCollapsed(false);
    await this.handleDroppedUploads(hostId, this.stateFor(hostId), paths, targetPath);
  }

  /** 确定最终上传目录：右栏拖拽取 SFTP 当前路径；终端区域拖拽查 SSH shell cwd。 */
  private async resolveDropDir(hostId: string, overPanel: boolean): Promise<string> {
    const current = this.stateFor(hostId).currentPath;
    if (overPanel) return current;
    const sessionId = activeSshSessionForHost(hostId);
    if (sessionId) {
      try {
        const cwd = await sshCurrentDir(sessionId);
        if (cwd && cwd.startsWith("/")) return normalizeRemotePath(cwd);
      } catch {
        // 查询失败回退到 SFTP 当前路径，不猜测。
      }
    }
    return hostMetricsMonitor.current().cwd ?? current;
  }

  private async handleDroppedUploads(
    hostId: string,
    state: HostSftpState,
    paths: string[],
    targetDir: string,
  ): Promise<void> {
    if (!state.sessionId) return;
    const existing = new Set(state.entries.map((entry) => entry.name));
    const plan = planDroppedUploads(paths, existing);
    const uploaded: string[] = [];
    const errors: string[] = [];
    for (const item of plan.accepted) {
      try {
        await sftpUpload(
          state.sessionId,
          hostId,
          joinRemote(targetDir, item.name),
          item.path,
        );
        uploaded.push(item.name);
      } catch (error) {
        errors.push(`${item.name}：${describeError(error)}`);
      }
    }
    const skipped = plan.skipped.map(
      (item) => `${item.name || item.path}（${item.reason}）`,
    );
    if (uploaded.length > 0) {
      await this.reloadDir(hostId, state.currentPath, true);
      await this.loadTasks();
      void this.pumpTasks();
    }
    const dir = this.displayDir(targetDir);
    const summary =
      uploaded.length > 0
        ? `已上传 ${uploaded.length} 个文件到 ${dir}：${uploaded.join("、")}`
        : "";
    const problems = [...errors, ...skipped];
    if (problems.length > 0) {
      const message = summary ? `${summary}；跳过/失败：${problems.join("；")}` : `拖拽上传未开始：${problems.join("；")}`;
      this.reportError(message);
      showTopRightNotice(message, "error");
    } else if (summary) {
      this.reportStatus(summary);
      showTopRightNotice(summary, "info");
    } else {
      const message = "没有可上传的文件";
      this.reportStatus(message);
      showTopRightNotice(message, "info");
    }
  }



  /**
   * 浏览器 DOM 拖放通道（不依赖 Tauri 原生拖拽事件）。
   * 拖入整个窗口即可：若 SFTP 尚未连接，先自动连接（有已保存密码直接用，
   * 否则弹出主机密码框），再上传到该主机的当前远端目录；不要求右栏已展开。
   */
  private readonly boundDragOver = (event: DragEvent): void => this.handleDomDragOver(event);
  private readonly boundDragLeave = (event: DragEvent): void => this.handleDomDragLeave(event);
  private readonly boundDrop = (event: DragEvent): void => this.handleDomDrop(event);

  private bindDocumentDrop(): void {
    if (this.documentDropBound) return;
    this.documentDropBound = true;
    document.addEventListener("dragover", this.boundDragOver);
    document.addEventListener("dragenter", this.boundDragOver);
    document.addEventListener("dragleave", this.boundDragLeave);
    document.addEventListener("drop", this.boundDrop);
  }

  private handleDomDragOver(event: DragEvent): void {
    event.preventDefault();
    if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
    const { hostId, state } = this.activeHostAndState();
    const host = hostId ? this.host(hostId) : undefined;
    this.dropOverPanel = Boolean((event.target as HTMLElement | null)?.closest("#right-sidebar"));
    const targetPath = this.dropTargetPath();
    const connected = Boolean(hostId && host && targetPath.connected);
    if (
      !this.dropOverlayVisible ||
      this.dropOverlayConnected !== connected ||
      this.dropOverlayHasHost !== Boolean(host) ||
      this.dropOverlayPath !== targetPath.path
    ) {
      this.dropOverlayVisible = true;
      this.dropOverlayConnected = connected;
      this.dropOverlayHasHost = Boolean(host);
      this.dropOverlayPath = targetPath.path;
      this.updateDropOverlay();
    }
  }

  private handleDomDragLeave(event: DragEvent): void {
    const related = event.relatedTarget as Node | null;
    if (related && document.documentElement.contains(related)) return;
    this.dropOverlayVisible = false;
    this.updateDropOverlay();
  }

  private handleDomDrop(event: DragEvent): void {
    event.preventDefault();
    event.stopPropagation();
    this.dropOverlayVisible = false;
    this.updateDropOverlay();
    const files = Array.from(event.dataTransfer?.files ?? []);
    if (files.length === 0) {
      this.reportStatus("未检测到可上传的本地文件");
      return;
    }
    const { hostId } = this.activeHostAndState();
    if (!hostId || !this.host(hostId)) {
      this.reportError("请先选择一台 SSH 主机，再拖拽文件上传");
      return;
    }
    if (!this.claimDrop()) return;
    this.dropOverPanel = Boolean((event.target as HTMLElement | null)?.closest("#right-sidebar"));
    void this.handleDroppedFilesAutoConnect(hostId, files, this.dropOverPanel);
  }

  /** 拖拽即上传：未连接先自动连接 SFTP，成功后再交给 handleDroppedFiles。 */
  private async handleDroppedFilesAutoConnect(
    hostId: string,
    files: File[],
    overPanel: boolean,
  ): Promise<void> {
    const state = this.stateFor(hostId);
    if (!state.sessionId) {
      await this.requestConnectForHost(hostId);
      if (!this.stateFor(hostId).sessionId) {
        const msg = "SFTP 未连接，拖拽上传已取消";
        this.reportError(msg);
        showTopRightNotice(msg, "error");
        return;
      }
    }
    const targetDir = await this.resolveDropDir(hostId, overPanel);
    if (this.store.get().rightCollapsed) this.store.setRightCollapsed(false);
    this.reportStatus(`正在上传 ${files.length} 个文件到 ${this.displayDir(targetDir)}…`);
    await this.handleDroppedFiles(hostId, this.stateFor(hostId), files, targetDir);
  }

  private async handleDroppedFiles(
    hostId: string,
    state: HostSftpState,
    files: File[],
    targetDir: string,
  ): Promise<void> {
    if (!state.sessionId) return;
    const existing = new Set(state.entries.map((entry) => entry.name));
    const accepted: File[] = [];
    const skipped: string[] = [];
    const taken = new Set(existing);
    for (const file of files) {
      const name = file.name;
      if (!name || name === "." || name === "..") {
        skipped.push(`${name || "文件"}（无法识别文件名）`);
        continue;
      }
      if (taken.has(name)) {
        skipped.push(
          `${name}（${
            existing.has(name)
              ? "当前目录已存在同名项（不覆盖已有文件）"
              : "本次拖拽中有同名文件，仅上传第一个"
          }）`,
        );
        continue;
      }
      // 浏览器无法从 File 判断是否为目录（webkitRelativePath 为空）；空文件按 0 字节上传。
      taken.add(name);
      accepted.push(file);
    }
    const uploaded: string[] = [];
    const errors: string[] = [];
    for (const file of accepted) {
      try {
        const base64 = await fileToBase64(file);
        await sftpUploadBytes(
          state.sessionId,
          hostId,
          joinRemote(targetDir, file.name),
          file.name,
          base64,
        );
        uploaded.push(file.name);
      } catch (error) {
        errors.push(`${file.name}：${describeError(error)}`);
      }
    }
    if (uploaded.length > 0) {
      await this.reloadDir(hostId, state.currentPath, true);
      await this.loadTasks();
    }
    const dir = this.displayDir(targetDir);
    const summary =
      uploaded.length > 0
        ? `已上传 ${uploaded.length} 个文件到 ${dir}：${uploaded.join("、")}`
        : "";
    const problems = [...errors, ...skipped];
    if (problems.length > 0) {
      const message = summary ? `${summary}；跳过/失败：${problems.join("；")}` : `拖拽上传未开始：${problems.join("；")}`;
      this.reportError(message);
      showTopRightNotice(message, "error");
    } else if (summary) {
      this.reportStatus(summary);
      showTopRightNotice(summary, "info");
    } else {
      const message = "没有可上传的文件";
      this.reportStatus(message);
      showTopRightNotice(message, "info");
    }
  }

  private bindEvents(): void {
    this.root.addEventListener("click", (event) => {
      const target = event.target as HTMLElement;
      const actionEl = target.closest<HTMLElement>("[data-sftp-action]");
      if (actionEl) {
        void this.handleAction(actionEl.dataset.sftpAction ?? "");
        return;
      }
      const cancel = target.closest<HTMLElement>("[data-task-cancel]");
      if (cancel) {
        void sftpCancelTask(cancel.dataset.taskCancel ?? "")
          .then(() => this.loadTasks())
          .catch((error) => this.reportError(`取消任务失败：${describeError(error)}`));
        return;
      }
      const pathButton = target.closest<HTMLElement>("[data-path]");
      if (pathButton) {
        void this.navigateTo(pathButton.dataset.path ?? "/");
        return;
      }
      const fileRow = target.closest<HTMLElement>("[data-file-name]");
      if (fileRow) {
        const { hostId, state } = this.activeHostAndState();
        if (hostId && state) {
          state.selectedName = fileRow.dataset.fileName ?? null;
          this.renderPanel();
          this.root
            .querySelector<HTMLElement>(`[data-file-name="${cssEscape(state.selectedName ?? "")}"]`)
            ?.focus();
        }
      }
    });
    this.root.addEventListener("dblclick", (event) => {
      const target = event.target as HTMLElement;
      const fileRow = target.closest<HTMLElement>("[data-file-name]");
      if (!fileRow) return;
      const name = fileRow.dataset.fileName ?? "";
      const kind = fileRow.dataset.fileKind ?? "";
      if (kind === "dir") {
        const { state } = this.activeHostAndState();
        if (state) void this.navigateTo(joinRemote(state.currentPath, name));
      } else {
        void this.downloadEntry(name);
      }
    });
    this.root.addEventListener("keydown", (event) => {
      const target = event.target as HTMLElement;
      if (!target.classList.contains("file-row")) return;
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        const { state } = this.activeHostAndState();
        if (!state) return;
        const name = target.dataset.fileName ?? "";
        if (target.dataset.fileKind === "dir") void this.navigateTo(joinRemote(state.currentPath, name));
        else {
          state.selectedName = name;
          this.renderPanel();
        }
      }
    });
    this.root.addEventListener("contextmenu", (event) => {
      const target = event.target as HTMLElement;
      const fileRow = target.closest<HTMLElement>("[data-file-name]");
      if (!fileRow) return;
      event.preventDefault();
      const { hostId, state } = this.activeHostAndState();
      if (!hostId || !state?.sessionId) return;
      const name = fileRow.dataset.fileName ?? "";
      const kind = fileRow.dataset.fileKind ?? "";
      if (!name) return;
      state.selectedName = name;
      this.renderPanel();
      this.openFileContextMenu(event.clientX, event.clientY, name, kind);
    });
  }

  private async handleAction(action: string): Promise<void> {
    const { hostId, state } = this.activeHostAndState();
    switch (action) {
      case "collapse":
        this.store.setRightCollapsed(true);
        break;
      case "expand":
        this.store.setRightCollapsed(false);
        break;
      case "connect":
        if (hostId) await this.requestConnectForHost(hostId);
        break;
      case "refresh":
        if (hostId && state?.sessionId) {
          await this.refreshAll(hostId);
        }
        break;
      case "upload":
        if (hostId) await this.uploadFlow(hostId);
        break;
      case "download":
        await this.downloadFlow();
        break;
      case "mkdir":
        if (hostId) await this.mkdirFlow(hostId);
        break;
      case "rename":
        if (hostId) await this.renameFlow(hostId);
        break;
      case "delete":
        if (hostId) await this.deleteFlow(hostId);
        break;
      case "toggle-hidden":
        if (hostId && state?.sessionId) {
          state.showHidden = !state.showHidden;
          await this.refreshAll(hostId);
        }
        break;
      default:
        break;
    }
  }

  private async refreshAll(hostId: string): Promise<void> {
    const state = this.stateFor(hostId);
    if (!state.sessionId) return;
    state.loading = true;
    try {
      const listing = await sftpListDir(state.sessionId, state.currentPath, state.showHidden);
      state.currentPath = normalizeRemotePath(listing.currentPath || state.currentPath);
      state.entries = listing.entries;
      state.stale = listing.stale;
      if (state.selectedName && !listing.entries.some((entry) => entry.name === state.selectedName)) {
        state.selectedName = null;
      }
      state.statusKind = "info";
      state.statusText = state.stale ? "目录已过期，请刷新" : `已刷新 · ${state.currentPath}/`;
    } catch (error) {
      state.statusKind = "error";
      state.statusText = `刷新失败：${describeError(error)}`;
    } finally {
      state.loading = false;
      this.renderPanel();
    }
  }

  private async navigateTo(path: string): Promise<void> {
    const { hostId, state } = this.activeHostAndState();
    if (!hostId || !state?.sessionId) return;
    await this.reloadDir(hostId, path);
  }

  private async mkdirFlow(hostId: string): Promise<void> {
    const state = this.stateFor(hostId);
    if (!state.sessionId) return;
    const name = await promptText({
      title: "新建文件夹",
      label: "文件夹名称（仅单级目录）",
      placeholder: "例如：uploads",
      confirmLabel: "创建文件夹",
      maxLength: 255,
      validate: validateSingleName,
    });
    if (name === null) return;
    try {
      await sftpMkdir(state.sessionId, name);
      await this.reloadDir(hostId, state.currentPath);
      this.reportStatus(`已创建文件夹“${name}”`);
    } catch (error) {
      this.reportError(`新建文件夹失败：${describeError(error)}`);
    }
  }

  private selectedEntry(state: HostSftpState): SftpEntry | undefined {
    return state.entries.find((entry) => entry.name === state.selectedName);
  }

  private async renameFlow(hostId: string): Promise<void> {
    const state = this.stateFor(hostId);
    if (!state.sessionId) return;
    const entry = this.selectedEntry(state);
    if (!entry) {
      this.reportStatus("请先在文件列表中选择要重命名的文件或文件夹");
      return;
    }
    const name = await promptText({
      title: "重命名",
      label: `将“${entry.name}”重命名为`,
      initial: entry.name,
      confirmLabel: "重命名",
      maxLength: 255,
      validate: (value) => {
        const single = validateSingleName(value);
        if (single) return single;
        if (value === entry.name) return "新名称与原名称相同";
        return null;
      },
    });
    if (name === null) return;
    try {
      await sftpRename(state.sessionId, entry.name, name);
      state.selectedName = null;
      await this.reloadDir(hostId, state.currentPath);
      this.reportStatus(`已重命名为“${name}”`);
    } catch (error) {
      this.reportError(`重命名失败：${describeError(error)}`);
    }
  }

  private async deleteFlow(hostId: string): Promise<void> {
    const state = this.stateFor(hostId);
    if (!state.sessionId) return;
    const entry = this.selectedEntry(state);
    if (!entry) {
      this.reportStatus("请先在文件列表中选择要删除的文件或文件夹");
      return;
    }
    const isDir = entry.kind === "dir";
    const confirmed = await confirmAction({
      title: "删除远端项目",
      message: `删除${isDir ? "文件夹" : "文件"}“${entry.name}”？`,
      detail: isDir
        ? "仅可删除空文件夹；非空目录请先清空。删除不可撤销，不会跟随符号链接。"
        : "此操作不可撤销。",
      confirmLabel: "删除",
      danger: true,
    });
    if (!confirmed) return;
    try {
      await sftpDelete(state.sessionId, entry.name, isDir);
      state.selectedName = null;
      await this.reloadDir(hostId, state.currentPath);
      this.reportStatus(`已删除“${entry.name}”`);
    } catch (error) {
      this.reportError(`删除失败：${describeError(error)}`);
    }
  }

  private async uploadFlow(hostId: string): Promise<void> {
    const state = this.stateFor(hostId);
    if (!state.sessionId) return;
    const localPath = await promptText({
      title: "上传文件",
      label: "本地文件路径",
      placeholder: "例如：/Users/you/Documents/report.txt",
      confirmLabel: "下一步",
      maxLength: 4096,
      hint: `将上传到远端目录：${state.currentPath}/`,
    });
    if (localPath === null) return;
    const remoteName = await promptText({
      title: "上传文件",
      label: "远端文件名（当前目录）",
      initial: baseName(localPath),
      confirmLabel: "开始上传",
      maxLength: 255,
      validate: validateSingleName,
      hint: "若远端已存在同名文件，上传将被拒绝（不覆盖已有文件）。",
    });
    if (remoteName === null) return;
    try {
      await sftpUpload(
        state.sessionId,
        hostId,
        joinRemote(state.currentPath, remoteName),
        localPath,
      );
      this.reportStatus(`已加入上传队列：${remoteName}`);
      await this.loadTasks();
      void this.pumpTasks();
    } catch (error) {
      this.reportError(`上传失败：${describeError(error)}`);
    }
  }

  private async downloadFlow(): Promise<void> {
    const { hostId, state } = this.activeHostAndState();
    if (!hostId || !state?.sessionId) return;
    let name = state.selectedName;
    if (!name) {
      const entry = state.entries.find(
        (item) => item.kind !== "dir" && item.name === state.selectedName,
      );
      if (entry) name = entry.name;
    }
    if (!name) {
      this.reportStatus("请先在文件列表中选择要下载的文件，或双击文件下载");
      return;
    }
    await this.downloadEntry(name);
  }

  /** 文件列表右键菜单：下载/上传/重命名/删除/刷新（复用既有操作与确认）。 */
  private openFileContextMenu(x: number, y: number, name: string, kind: string): void {
    const isDir = kind === "dir";
    const { state } = this.activeHostAndState();
    if (!state) return;
    const anchor = document.createElement("button");
    anchor.type = "button";
    anchor.style.position = "fixed";
    anchor.style.left = `${x}px`;
    anchor.style.top = `${y}px`;
    anchor.hidden = true;
    document.body.append(anchor);
    openMenu(
      anchor,
      [
        {
          label: isDir ? "下载（文件夹暂不支持）" : "下载文件",
          icon: "download",
          disabled: isDir,
          onSelect: () => void this.downloadEntry(name),
        },
        {
          label: "上传文件到此目录",
          icon: "upload",
          onSelect: () => void this.handleAction("upload"),
        },
        { label: "", separator: true, onSelect: () => undefined },
        { label: "重命名", icon: "edit", onSelect: () => void this.handleAction("rename") },
        {
          label: "删除",
          icon: "trash",
          danger: true,
          onSelect: () => void this.handleAction("delete"),
        },
        { label: "", separator: true, onSelect: () => undefined },
        { label: "刷新目录", icon: "refresh", onSelect: () => void this.handleAction("refresh") },
      ],
      { point: { x, y } },
    );
    window.setTimeout(() => anchor.remove(), 0);
  }

  private async downloadEntry(name: string): Promise<void> {
    const { hostId, state } = this.activeHostAndState();
    if (!hostId || !state?.sessionId) return;
    const entry = state.entries.find((item) => item.name === name);
    if (entry?.kind === "dir") {
      this.reportStatus("文件夹下载暂不支持（仅支持文件）");
      return;
    }
    const localPath = await promptText({
      title: "下载文件",
      label: `保存 ${name} 到本地路径`,
      initial: `/tmp/${name}`,
      confirmLabel: "开始下载",
      maxLength: 4096,
      hint: "若本地已存在同名文件，下载结果可能覆盖；请确认目标路径后继续。",
    });
    if (localPath === null) return;
    try {
      await sftpDownload(state.sessionId, hostId, joinRemote(state.currentPath, name), localPath);
      this.reportStatus(`已加入下载队列：${name}`);
      await this.loadTasks();
      void this.pumpTasks();
    } catch (error) {
      this.reportError(`下载失败：${describeError(error)}`);
    }
  }

  // ---------------------------------------------------------------- 传输任务/事件

  private async loadTasks(): Promise<void> {
    try {
      const tasks = await sftpTasks();
      for (const [hostId, state] of this.states) {
        state.tasks = tasks.filter((task) => task.hostId === hostId);
      }
      if (!this.store.get().rightCollapsed) this.renderPanel();
    } catch {
      // 任务列表读取失败不影响目录操作。
    }
  }

  private async pumpTasks(): Promise<void> {
    try {
      let more = true;
      while (more) {
        more = await sftpPump();
      }
      await this.loadTasks();
    } catch {
      // 驱动失败由任务状态/事件体现；不自动重试。
    }
  }

  private handleSftpEvent(event: SftpProgressEvent): void {
    if (this.disposed) return;
    if (event.type === "finished") {
      const active = this.activeHostId();
      const activeState = active ? this.states.get(active) : undefined;
      const announce = (): void => {
        switch (event.status) {
          case "completed":
            this.reportStatus("传输完成");
            break;
          case "integrity_failed":
            this.reportError("校验失败：文件未标记为完整");
            break;
          case "cancelled":
            this.reportStatus("传输已取消");
            break;
          case "unknown":
            this.reportError("传输结果未知（未自动重试）");
            break;
          case "failed":
            this.reportError("传输失败（未自动重试）");
            break;
          case "interrupted":
            this.reportError("传输已中断（未完成，不自动续传）");
            break;
          default:
            break;
        }
      };
      if (active && activeState?.sessionId) {
        void this.reloadDir(active, activeState.currentPath, true).then(() => {
          void this.loadTasks();
          announce();
        });
      } else {
        void this.loadTasks();
        announce();
      }
      return;
    }
    void this.loadTasks();
  }
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(1)} ${units[unit]}`;
}

function formatMtime(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds) || seconds <= 0) return "—";
  const date = new Date(seconds * 1000);
  if (Number.isNaN(date.getTime())) return "—";
  const pad = (value: number): string => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function validateSingleName(value: string): string | null {
  if (!value) return "名称不能为空";
  if (value === "." || value === "..") return "名称不能为 . 或 ..";
  if (value.includes("/") || value.includes("\\")) return "名称不能包含路径分隔符";
  if (value.length > 255) return "名称不能超过 255 个字符";
  return null;
}

function describeError(value: unknown): string {
  const error = value as { code?: string; message?: string };
  if (typeof error === "object" && error !== null && typeof error.code === "string") {
    return `${error.code}：${error.message}`;
  }
  return String(value);
}

function createLogLinkButton(): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "log-link-button";
  button.textContent = "查看本地错误日志";
  button.addEventListener("click", () => {
    void openLogViewer();
  });
  return button;
}

/** 把拖入的 File 读成 base64（无 `data:` 前缀），供 `sftp_upload_bytes` 直传。 */
async function fileToBase64(file: File): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  let binary = "";
  const chunk = 0x8000;
  for (let index = 0; index < bytes.length; index += chunk) {
    binary += String.fromCharCode(...bytes.subarray(index, index + chunk));
  }
  return btoa(binary);
}
