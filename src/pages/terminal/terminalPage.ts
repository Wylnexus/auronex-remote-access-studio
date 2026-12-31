//! 中间 SSH 终端工作区（三栏布局 · 中栏）：
//! 第一层主机工作区标签 `[10.10.10.10 ×] [+]`；第二层会话子标签
//! `[会话名 ×] [+]`；第三层工具栏（连接状态/重连/新建会话/SFTP/广播输入/
//! 复制/粘贴/搜索/清屏/更多）；下方深色 xterm.js 终端。
//!
//! 每个命名会话（左侧树/子标签）是一条独立的 SSH 连接；切换会话只切换视图，
//! 不影响其他会话。会话定义与工作区布局由 WorkspaceStore 管理；连接状态与
//! 终端内容不持久化，断连后不自动重连。安全/复制/查找/节流规则沿用既有实现。

import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import {
  deleteHostPassword,
  saveHostPassword,
  type HostView,
} from "../../services/tauri_api/hosts";
import { FindBarController } from "./findBar";
import {
  OutputThrottle,
  stripDangerousSequences,
  truncateLongLine,
} from "../../stores/outputGuard";
import {
  hostKeyForget,
  hostKeyTrust,
  listenSshEvents,
  normalizeError,
  sshAuthRespond,
  sshConnect,
  sshDisconnect,
  sshResize,
  sshSendInput,
  type ConnectAuth,
  type SshEvent,
} from "../../services/tauri_api/ssh";
import {
  classifyPaste,
  decodeOutput,
  describeConnectError,
  describeInputError,
  isPlainEnterKey,
  pasteConfirmMessage,
} from "../../stores/terminalInput";
import { classifyCopy, copyConfirmMessage } from "../../stores/clipboardPolicy";
import { openLogViewer } from "../recovery/logViewer";
import { icon } from "../../components/icons";
import { escapeAttr, escapeHtml } from "../../components/html";
import { openMenu } from "../../components/menu";
import { confirmAction, promptText } from "../../components/uiDialog";
import { displayHostAddress } from "../../stores/sidebarTree";
import { hostMetricsMonitor, setActiveSshSession } from "../../stores/hostMetrics";
import { nextSessionName, sanitizeSessionName, sessionKey } from "../../stores/workspace";
import type { WorkspaceStore } from "../../stores/workspaceStore";
import {
  isBusyStatus,
  statusLabel,
  type SessionLiveStatus,
} from "../../stores/sessionStatus";
import {
  duplicateSessionShortcutLabel,
  isDuplicateSessionShortcut,
} from "../../stores/sessionShortcuts";

export interface TerminalWorkspaceCallbacks {
  /** 实时状态变化（含新增/删除会话时的默认 idle），供左侧树渲染状态点。 */
  onLiveStatusesChanged: (statuses: Map<string, SessionLiveStatus>) => void;
  /** 请求打开 SFTP 文件面板并连接当前主机。 */
  onRequestSftp: (hostId: string) => void;
  /** 主机标签栏“+” → 打开新建主机表单。 */
  onRequestNewHost: () => void;
  /** 打开“设置与帮助”浮层。 */
  onOpenSettings: () => void;
  /** 已保存密码状态变化（保存/清除）后请求主控制器刷新主机数据。 */
  onHostsChanged: () => void;
  /** 发起 SSH 连接时通知主控制器自动回收左右导航栏（sshyard 风格：终端优先）。 */
  onConnectStarted?: () => void;
}

interface ConnectAttempt {
  auth: ConnectAuth;
  /** 复用本机保存或本次运行已记住的密码（此时 auth 为占位密码）。 */
  useSavedPassword: boolean;
  /** 密码认证成功后是否保存到本机加密文件（仅用户明确勾选）。 */
  savePassword: boolean;
}

interface TerminalRuntime {
  terminal: Terminal;
  fit: FitAddon;
  container: HTMLElement;
  cols: number;
  rows: number;
  findBar?: FindBarController;
  throttle: OutputThrottle;
  /** 跨 base64 分块保持多字节 UTF-8 字符完整（RT-07-12/19）。 */
  decoder: TextDecoder;
}

interface LiveSession {
  sessionId: string | null;
  status: SessionLiveStatus;
  message: string;
  reason: string;
  runtime: TerminalRuntime | null;
  remoteTitle: string;
  pendingAuth: ConnectAttempt | null;
}

const TERMINAL_SUPPORTS_256_COLOR = true;

const TERMINAL_THEME = {
  background: "#111318",
  foreground: "#d7dce2",
  cursor: "#7db4ff",
  cursorAccent: "#111318",
  selectionBackground: "rgba(110, 168, 254, 0.30)",
  black: "#1b1f27",
  red: "#e06c75",
  green: "#98c379",
  yellow: "#e5c07b",
  blue: "#61afef",
  magenta: "#c678dd",
  cyan: "#56b6c2",
  white: "#d7dce2",
  brightBlack: "#5c6370",
  brightRed: "#ef7b85",
  brightGreen: "#b3d68f",
  brightYellow: "#f0d197",
  brightBlue: "#82c4ff",
  brightMagenta: "#d79bea",
  brightCyan: "#7fd3de",
  brightWhite: "#f0f2f5",
};

export class TerminalPage {
  private readonly root: HTMLElement;
  private readonly store: WorkspaceStore;
  private readonly callbacks: TerminalWorkspaceCallbacks;
  private readonly getHosts: () => HostView[];
  private hosts: HostView[] = [];
  private readonly live = new Map<string, LiveSession>();
  private readonly sessionIdToKey = new Map<string, string>();
  private readonly runtimes = new Map<string, TerminalRuntime>();
  private unlisten: (() => void) | null = null;
  private unsubscribe: (() => void) | null = null;
  private resizeObserver: ResizeObserver | null = null;
  /** 广播目标：null=关闭；{hostId}=向该 IP 下全部已连接会话广播；{hostId:"*"}=全 IP 广播。 */
  private broadcastTarget: { hostId: string } | null = null;
  private statusNote = "";
  private statusKind: "info" | "error" = "info";
  private mountedKey: string | null = null;
  private lastActiveKey: string | null = null;
  private dialogKey: string | null = null;
  /** 防止断开态回车重连在 xterm 与 document 两处处理器中重复触发。 */
  private enterReconnectGuard = false;
  private keydownHandler: ((event: KeyboardEvent) => void) | null = null;
  private readonly toolClickHandler = (event: MouseEvent): void => {
    const button = (event.target as HTMLElement | null)?.closest<HTMLElement>("[data-tool]");
    if (!button || (button as HTMLButtonElement).disabled) return;
    if (!button.closest(".term-actions")) return;
    event.preventDefault();
    void this.handleTool(button.dataset.tool ?? "", button);
  };
  /** 正在等待 `ssh_connect` 返回的会话 key（用于关联连接早期事件）。 */
  private inflightKeys: string[] = [];
  /** 无法立即关联会话的事件暂存（连接返回后重放）。 */
  private readonly pendingEvents = new Map<string, SshEvent[]>();
  private disposed = false;

  constructor(
    root: HTMLElement,
    store: WorkspaceStore,
    getHosts: () => HostView[],
    callbacks: TerminalWorkspaceCallbacks,
  ) {
    this.root = root;
    this.store = store;
    this.callbacks = callbacks;
    this.getHosts = getHosts;
  }

  getHost(hostId: string): HostView | undefined {
    return this.hosts.find((host) => host.id === hostId) ?? this.getHosts().find((host) => host.id === hostId);
  }

  async init(): Promise<void> {
    this.hosts = this.getHosts();
    this.renderShell();
    this.unlisten = await listenSshEvents((event) => this.handleEvent(event));
    this.unsubscribe = this.store.subscribe(() => this.handleStoreChange());
    this.resizeObserver = new ResizeObserver(() => this.fitActive());
    const viewport = this.root.querySelector<HTMLElement>("#terminal-viewport");
    if (viewport) this.resizeObserver.observe(viewport);
    this.keydownHandler = (event) => {
      if (isDuplicateSessionShortcut(event)) {
        const target = event.target as HTMLElement | null;
        if (
          target &&
          (target.closest("dialog") ||
            target.closest("#overlay-root") ||
            target.closest(".xterm") ||
            target.closest("input, textarea, select, [contenteditable='true']"))
        ) {
          return;
        }
        event.preventDefault();
        void this.duplicateActiveSession();
        return;
      }
      if (!isPlainEnterKey(event)) return;
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.closest("dialog") ||
          target.closest("#overlay-root") ||
          target.closest("input, textarea, select, [contenteditable='true']") ||
          target.closest("button, a, [role='button']") ||
          target.closest(".find-bar"))
      ) {
        return;
      }
      // xterm 聚焦时的回车由 wireTerminal 的自定义处理器处理，这里只兜底
      // （例如断开后焦点落在终端容器/页面非输入元素上）。
      if (target?.closest(".xterm")) return;
      if (!this.connectOnEnterIfNotConnected()) return;
      event.preventDefault();
    };
    document.addEventListener("keydown", this.keydownHandler);
    document.addEventListener("click", this.toolClickHandler);
    this.emitStatuses();
    this.renderChrome();
    this.renderActiveViewport();
  }

  dispose(): void {
    this.disposed = true;
    this.unlisten?.();
    this.unlisten = null;
    this.unsubscribe?.();
    this.unsubscribe = null;
    this.resizeObserver?.disconnect();
    this.resizeObserver = null;
    if (this.keydownHandler) {
      document.removeEventListener("keydown", this.keydownHandler);
      this.keydownHandler = null;
    }
    document.removeEventListener("click", this.toolClickHandler);
    for (const key of [...this.runtimes.keys()]) this.disposeRuntime(key);
    for (const live of this.live.values()) {
      if (live.sessionId) void sshDisconnect(live.sessionId).catch(() => {});
    }
    this.live.clear();
    setActiveSshSession("", null);
    hostMetricsMonitor.setSession(null, "");
    this.sessionIdToKey.clear();
    this.inflightKeys = [];
    this.pendingEvents.clear();
  }

  setHosts(hosts: HostView[]): void {
    this.hosts = hosts;
    if (!this.root.querySelector(".workspace-shell")) return;
    this.renderChrome();
    this.renderActiveViewport();
  }

  /** 新建/复制子标签后由主控制器调用：已保存密码则自动连接，否则打开连接对话框。 */
  connectSession(hostId: string, sessionId: string): void {
    this.store.openSession(hostId, sessionId);
    const host = this.getHost(hostId);
    if (host?.hasSavedPassword) this.beginSavedPasswordConnect(hostId, sessionId);
    else this.openConnectDialog(hostId, sessionId);
  }

  /**
   * 新建主机后自动连接：确保存在子标签（默认“标签1”），按“创建时填写的密码 →
   * 已保存密码 → 连接对话框”的顺序建立 SSH 连接。
   */
  autoConnectHost(
    hostId: string,
    initial?: { password: string; savePassword: boolean } | null,
  ): void {
    const host = this.getHost(hostId);
    if (!host) return;
    this.store.openHost(hostId);
    const sessions = this.store.get().sessionsByHost[hostId] ?? [];
    const session = sessions[0] ?? this.store.addSession(hostId, nextSessionName(sessions));
    this.store.openSession(hostId, session.id);
    if (initial && initial.password) {
      void this.beginConnect(
        hostId,
        session.id,
        {
          auth: { method: "password", password: initial.password },
          useSavedPassword: false,
          savePassword: initial.savePassword,
        },
        null,
      );
    } else if (host.hasSavedPassword) {
      this.beginSavedPasswordConnect(hostId, session.id);
    } else {
      this.openConnectDialog(hostId, session.id);
    }
  }

  /** 左侧树删除会话时由主控制器调用：断开并清理运行时（不修改 store）。 */
  closeSession(hostId: string, sessionId: string): void {
    const key = sessionKey(hostId, sessionId);
    this.cleanupSession(key);
    if (this.mountedKey === key) this.mountedKey = null;
    this.emitStatuses();
    this.renderChrome();
    this.renderActiveViewport();
  }

  /** 主机被删除时由主控制器调用：断开并清理该主机的全部会话运行时。 */
  disposeHost(hostId: string): void {
    const keys = [...this.live.keys()].filter((key) => key.startsWith(`${hostId}:`));
    for (const key of keys) this.cleanupSession(key);
    for (const key of [...this.runtimes.keys()]) {
      if (key.startsWith(`${hostId}:`)) this.disposeRuntime(key);
    }
    if (this.mountedKey?.startsWith(`${hostId}:`)) this.mountedKey = null;
    this.emitStatuses();
    this.renderChrome();
    this.renderActiveViewport();
  }

  // ---------------------------------------------------------------- 状态

  private activeContext(): {
    hostId: string | null;
    sessionId: string | null;
    key: string | null;
  } {
    const ws = this.store.get();
    const hostId = ws.activeHostId;
    if (!hostId) return { hostId: null, sessionId: null, key: null };
    const sessions = ws.sessionsByHost[hostId] ?? [];
    const remembered = ws.activeSessionByHost[hostId] ?? null;
    const sessionId =
      remembered && sessions.some((session) => session.id === remembered)
        ? remembered
        : (sessions[0]?.id ?? null);
    return { hostId, sessionId, key: sessionId ? sessionKey(hostId, sessionId) : null };
  }

  private liveFor(key: string): LiveSession | undefined {
    return this.live.get(key);
  }

  private ensureLive(key: string): LiveSession {
    let live = this.live.get(key);
    if (!live) {
      live = {
        sessionId: null,
        status: "idle",
        message: "",
        reason: "",
        runtime: null,
        remoteTitle: "",
        pendingAuth: null,
      };
      this.live.set(key, live);
    }
    return live;
  }

  private sessionName(hostId: string, sessionId: string): string {
    return (
      (this.store.get().sessionsByHost[hostId] ?? []).find((session) => session.id === sessionId)
        ?.name ?? "会话"
    );
  }

  private emitStatuses(): void {
    const ws = this.store.get();
    const statuses = new Map<string, SessionLiveStatus>();
    for (const [hostId, sessions] of Object.entries(ws.sessionsByHost)) {
      for (const session of sessions) {
        const key = sessionKey(hostId, session.id);
        statuses.set(key, this.live.get(key)?.status ?? "idle");
      }
    }
    this.callbacks.onLiveStatusesChanged(statuses);
  }

  private setStatus(key: string, patch: Partial<LiveSession>): void {
    const live = this.ensureLive(key);
    Object.assign(live, patch);
    this.emitStatuses();
    this.syncMetricsMonitor();
  }

  private reportStatus(message: string): void {
    this.statusKind = "info";
    this.statusNote = message;
    this.renderStatusArea();
  }

  private reportError(message: string): void {
    this.statusKind = "error";
    this.statusNote = message;
    this.renderStatusArea();
  }

  private clearStatus(): void {
    this.statusNote = "";
    this.statusKind = "info";
  }

  // ---------------------------------------------------------------- 渲染骨架

  private renderShell(): void {
    this.root.innerHTML = `
      <section class="workspace-shell" aria-label="SSH 工作区">
        <div class="host-tabbar" aria-label="主机工作区">
          <div class="host-tabs" id="host-tabs" role="tablist" aria-label="打开的主机"></div>
          <button type="button" class="tab-add" id="host-tab-add" title="新建 SSH 主机" aria-label="新建 SSH 主机">${icon("plus", 15)}</button>
        </div>
        <div class="session-tabbar" id="session-tabbar">
          <div class="session-tabs" id="session-tabs" role="tablist" aria-label="会话标签"></div>
          <button type="button" class="tab-add" id="session-duplicate" title="复制当前子标签为下一个“标签N”（${duplicateSessionShortcutLabel()}）" aria-label="复制当前子标签">${icon("copy", 14)}</button>
          <button type="button" class="tab-add" id="session-tab-add" title="新建会话" aria-label="新建会话">${icon("plus", 14)}</button>
        </div>
        <div class="terminal-body">
          <div id="terminal-viewport" class="terminal-viewport"></div>
        </div>
        <dialog id="terminal-dialog" class="terminal-dialog"></dialog>
      </section>`;

    this.root.querySelector<HTMLButtonElement>("#host-tab-add")?.addEventListener("click", () => {
      this.callbacks.onRequestNewHost();
    });
    this.root.querySelector<HTMLButtonElement>("#session-tab-add")?.addEventListener("click", () => {
      void this.promptNewSession();
    });
    this.root.querySelector<HTMLButtonElement>("#session-duplicate")?.addEventListener("click", () => {
      void this.duplicateActiveSession();
    });

    const hostTabs = this.root.querySelector<HTMLElement>("#host-tabs")!;
    hostTabs.addEventListener("click", (event) => {
      const target = event.target as HTMLElement;
      const closeButton = target.closest<HTMLElement>('[data-action="close-host"]');
      if (closeButton) {
        event.stopPropagation();
        void this.requestCloseHost(closeButton.dataset.hostId ?? "");
        return;
      }
      const tab = target.closest<HTMLElement>("[data-host-id]");
      if (tab?.dataset.hostId) this.store.openHost(tab.dataset.hostId);
    });

    const sessionTabs = this.root.querySelector<HTMLElement>("#session-tabs")!;
    sessionTabs.addEventListener("click", (event) => {
      const target = event.target as HTMLElement;
      const closeButton = target.closest<HTMLElement>('[data-action="close-session"]');
      if (closeButton) {
        event.stopPropagation();
        const hostId = closeButton.dataset.hostId ?? "";
        const sessionId = closeButton.dataset.sessionId ?? "";
        void this.requestCloseSession(hostId, sessionId);
        return;
      }
      const tab = target.closest<HTMLElement>("[data-session-id]");
      if (tab?.dataset.hostId && tab.dataset.sessionId) {
        this.store.openSession(tab.dataset.hostId, tab.dataset.sessionId);
      }
    });


    const viewport = this.root.querySelector<HTMLElement>("#terminal-viewport")!;
    viewport.addEventListener("click", (event) => {
      const target = (event.target as HTMLElement).closest<HTMLElement>("[data-empty-action]");
      if (!target) return;
      const action = target.dataset.emptyAction;
      if (action === "quick-connect") {
        const last = [...this.hosts]
          .filter((host) => host.lastConnectedAt !== null)
          .sort((a, b) => (b.lastConnectedAt ?? 0) - (a.lastConnectedAt ?? 0))[0];
        const candidate = last ?? this.hosts[0] ?? this.getHosts()[0];
        if (candidate) this.autoConnectHost(candidate.id);
        else this.callbacks.onRequestNewHost();
      } else if (action === "new-host") this.callbacks.onRequestNewHost();
      else if (action === "new-session") void this.promptNewSession();
      else if (action === "connect") {
        const { hostId, sessionId } = this.activeContext();
        if (hostId && sessionId) {
          const host = this.getHost(hostId);
          if (host?.hasSavedPassword) this.beginSavedPasswordConnect(hostId, sessionId);
          else this.openConnectDialog(hostId, sessionId);
        }
      }
    });
  }

  // ---------------------------------------------------------------- 渲染：标签/工具栏/视口

  private handleStoreChange(): void {
    if (this.disposed) return;
    const activeKey = this.activeContext().key;
    if (activeKey !== this.lastActiveKey) {
      this.lastActiveKey = activeKey;
      this.clearStatus();
    }
    this.emitStatuses();
    this.syncMetricsMonitor();
    this.renderChrome();
    this.renderActiveViewport();
  }

  /** 把当前活动 SSH 会话同步给资源监控器（底部栏与右栏共用）。 */
  private syncMetricsMonitor(): void {
    const { hostId, key } = this.activeContext();
    const live = key ? this.live.get(key) : undefined;
    const sessionId = live?.status === "connected" ? live.sessionId : null;
    const host = hostId ? this.getHost(hostId) : undefined;
    const label = host ? displayHostAddress(host.address) : hostId ?? "";
    setActiveSshSession(hostId ?? "", sessionId ?? null);
    hostMetricsMonitor.setSession(sessionId ?? null, label);
  }

  private renderChrome(): void {
    this.renderHostTabs();
    this.renderSessionTabs();
    this.renderToolbar();
    this.renderStatusArea();
  }

  private renderHostTabs(): void {
    const bar = this.root.querySelector<HTMLElement>("#host-tabs");
    if (!bar) return;
    const ws = this.store.get();
    bar.innerHTML = ws.openHosts
      .map((hostId) => {
        const host = this.getHost(hostId);
        const address = host ? displayHostAddress(host.address) : hostId;
        const sessions = ws.sessionsByHost[hostId] ?? [];
        const statuses = sessions.map(
          (session) => this.live.get(sessionKey(hostId, session.id))?.status ?? "idle",
        );
        const aggregate = aggregateStatus(statuses);
        const active = ws.activeHostId === hostId;
        return `
          <div class="host-tab ${active ? "active" : ""} ${aggregate === "connected" ? "has-connection" : ""}"
               role="tab" aria-selected="${active}" tabindex="0"
               data-host-id="${escapeAttr(hostId)}"
               title="${escapeAttr(host ? `${address}${host.name && host.name !== host.address ? " · " + host.name : ""}（${host.username}）` : address)}">
            <span class="tab-status status-${aggregate}" aria-hidden="true"></span>
            <span class="host-tab-label">${escapeHtml(address)}</span>
            <button type="button" class="tab-close" data-action="close-host" data-host-id="${escapeAttr(hostId)}"
                    title="关闭主机工作区" aria-label="关闭主机工作区 ${escapeAttr(address)}">${icon("close", 12)}</button>
          </div>`;
      })
      .join("");
  }

  private renderSessionTabs(): void {
    const bar = this.root.querySelector<HTMLElement>("#session-tabbar");
    if (!bar) return;
    const { hostId, sessionId: activeSessionId } = this.activeContext();
    const tabs = this.root.querySelector<HTMLElement>("#session-tabs");
    if (!tabs) return;
    if (!hostId) {
      bar.hidden = true;
      tabs.innerHTML = "";
      const duplicateButton = this.root.querySelector<HTMLButtonElement>("#session-duplicate");
      if (duplicateButton) duplicateButton.disabled = true;
      return;
    }
    bar.hidden = false;
    const sessions = this.store.get().sessionsByHost[hostId] ?? [];
    const duplicateButton = this.root.querySelector<HTMLButtonElement>("#session-duplicate");
    if (duplicateButton) duplicateButton.disabled = sessions.length === 0;
    tabs.innerHTML = sessions
      .map((session) => {
        const key = sessionKey(hostId, session.id);
        const live = this.live.get(key);
        const status = live?.status ?? "idle";
        const active = session.id === activeSessionId;
        const title = live?.remoteTitle ? `${session.name} · ${live.remoteTitle}` : session.name;
        return `
          <div class="session-tab ${active ? "active" : ""}" role="tab" aria-selected="${active}" tabindex="0"
               data-host-id="${escapeAttr(hostId)}" data-session-id="${escapeAttr(session.id)}"
               title="${escapeAttr(`${title} · ${statusLabel(status)}`)}">
            <span class="tab-status status-${status}" aria-hidden="true"></span>
            <span class="session-tab-label">${escapeHtml(session.name)}</span>
            <button type="button" class="tab-close" data-action="close-session"
                    data-host-id="${escapeAttr(hostId)}" data-session-id="${escapeAttr(session.id)}"
                    title="关闭会话" aria-label="关闭会话 ${escapeAttr(session.name)}">${icon("close", 12)}</button>
          </div>`;
      })
      .join("");
  }

  /** 工具栏已迁移到右侧导航栏（#right-term-tools）：右侧栏每次重绘后调用回填。 */
  public mountToolbarIntoRightSidebar(): void {
    this.renderToolbar();
    this.renderStatusArea();
  }

  private renderToolbar(): void {
    const toolbar = document.querySelector<HTMLElement>("#right-term-tools");
    if (!toolbar) return;
    const { hostId, sessionId, key } = this.activeContext();
    if (!hostId) {
      toolbar.hidden = true;
      toolbar.innerHTML = "";
      this.renderStatusArea();
      return;
    }
    toolbar.hidden = false;
    const live = key ? this.live.get(key) : undefined;
    const status = live?.status ?? "idle";
    const runtime = key ? this.runtimes.get(key) : undefined;
    const hasSession = Boolean(sessionId);
    const connectedCount = (this.store.get().sessionsByHost[hostId] ?? []).filter(
      (session) => this.live.get(sessionKey(hostId, session.id))?.status === "connected",
    ).length;
    const tools: Array<{
      tool: string;
      label: string;
      title: string;
      iconName: string;
      active?: boolean;
      disabled?: boolean;
    }> = [
      {
        tool: "reconnect",
        label: "重新连接",
        title: "重新连接当前会话",
        iconName: "refresh",
        disabled: !hasSession,
      },
      { tool: "new-session", label: "新建会话", title: "在当前主机下新建独立会话", iconName: "plus" },
      {
        tool: "sftp",
        label: "SFTP 文件",
        title: "SFTP 文件传输（展开右侧文件面板）",
        iconName: "sftp",
      },
      {
        tool: "broadcast",
        label: "广播输入",
        title: "广播输入：点击选择按 IP 节点广播（可切换当前 IP / 全部 IP / 关闭）",
        iconName: "broadcast",
        active: this.broadcastTarget !== null,
      },
      {
        tool: "copy",
        label: "复制",
        title: "复制所选文本",
        iconName: "copy",
        disabled: !runtime,
      },
      {
        tool: "paste",
        label: "粘贴",
        title: "粘贴剪贴板文本（多行先确认）",
        iconName: "paste",
        disabled: !runtime || status !== "connected",
      },
      {
        tool: "find",
        label: "搜索",
        title: "终端搜索（⌘F / Ctrl+F）",
        iconName: "find",
        disabled: !runtime,
      },
      {
        tool: "clear",
        label: "清屏",
        title: "清空终端显示（不影响远端会话）",
        iconName: "clear",
        disabled: !runtime,
      },
      { tool: "more", label: "更多", title: "更多操作", iconName: "more" },
    ];
    toolbar.classList.add("term-actions");
    toolbar.hidden = false;
    toolbar.innerHTML = `
      <div class="toolbar-status" id="terminal-status" role="status" aria-live="polite"></div>
      <div class="toolbar-tools">
        ${tools
          .map(
            (item) => `
          <button type="button" class="tool-btn ${item.active ? "active" : ""}" data-tool="${item.tool}"
                  title="${escapeAttr(item.title)}" aria-label="${escapeAttr(item.title)}"
                  ${item.active !== undefined ? `aria-pressed="${item.active}"` : ""}
                  ${item.disabled ? "disabled" : ""}>
            ${icon(item.iconName, 13)}<span>${escapeHtml(item.label)}</span>
          </button>`,
          )
          .join("")}
      </div>
      <span class="toolbar-broadcast-hint" title="广播目标与已连接会话数">${this.broadcastLabel(connectedCount)}</span>`;
  }

  private renderStatusArea(): void {
    const area = document.querySelector<HTMLElement>("#terminal-status");
    if (!area) return;
    const { hostId, sessionId, key } = this.activeContext();
    if (!hostId) {
      area.innerHTML = "";
      return;
    }
    const live = key ? this.live.get(key) : undefined;
    const status = live?.status ?? "idle";
    const sessionName = sessionId ? this.sessionName(hostId, sessionId) : "";
    let message = "";
    let isError = false;
    if (status === "disconnected") {
      isError = true;
      message = `已断开（${live?.reason || "unknown"}）：${live?.message || "连接已结束"}${live?.remoteTitle ? ` · ${live.remoteTitle}` : ""} · 按回车重新连接`;
    } else if (status === "failed") {
      isError = true;
      message = "连接失败，按回车重试或查看本地错误日志";
    } else if (status === "connected") {
      message = live?.remoteTitle ? `${sessionName} · ${live.remoteTitle}` : sessionName;
    } else if (isBusyStatus(status)) {
      message = `${sessionName} · ${statusLabel(status)}`;
    } else {
      message = sessionName ? `${sessionName} · 未连接 · 按回车连接` : "请选择或新建会话";
    }
    if (this.statusNote) {
      message = this.statusNote;
      isError = this.statusKind === "error";
    }
    area.innerHTML = `
      <span class="conn-pill status-${status}"><span class="conn-dot"></span>${statusLabel(status)}</span>
      <span class="conn-message ${isError ? "error" : ""}">${escapeHtml(message)}</span>`;
    if (isError) {
      const messageEl = area.querySelector<HTMLElement>(".conn-message");
      if (messageEl) messageEl.append(createLogLinkButton());
    }
  }

  private renderActiveViewport(): void {
    const viewport = this.root.querySelector<HTMLElement>("#terminal-viewport");
    if (!viewport) return;
    const ws = this.store.get();
    const { hostId, sessionId, key } = this.activeContext();

    if (!hostId) {
      this.mountedKey = null;
      viewport.innerHTML = this.emptyWelcomeHtml();
      return;
    }
    const host = this.getHost(hostId);
    if (!sessionId || !key) {
      this.mountedKey = null;
      const address = host ? displayHostAddress(host.address) : hostId;
      viewport.innerHTML = `
        <div class="terminal-empty-state">
          <div class="empty-prompt-line"><span class="prompt-prefix">[未连接]</span> 主机 ${escapeHtml(address)} 还没有会话</div>
          <p class="empty-hint">每个子标签是一条独立的 SSH 连接。点击下方按钮创建子标签（默认“标签1”“标签2”……，可自定义名称）。</p>
          <div class="empty-actions">
            <button type="button" class="btn btn-accent" data-empty-action="new-session">${icon("plus", 14)} 新建会话</button>
          </div>
        </div>`;
      return;
    }
    const live = this.live.get(key);
    const status = live?.status ?? "idle";
    const runtime = this.runtimes.get(key);
    if (runtime && live && status !== "idle") {
      if (this.mountedKey !== key || !viewport.contains(runtime.container)) {
        viewport.replaceChildren(runtime.container);
        this.mountedKey = key;
        this.fitActive();
        if (status === "connected" || isBusyStatus(status)) runtime.terminal.focus();
      }
      return;
    }
    this.mountedKey = null;
    const name = this.sessionName(hostId, sessionId);
    viewport.innerHTML = `
      <div class="terminal-empty-state">
        <div class="empty-prompt-line"><span class="prompt-prefix">[未连接]</span> 会话“${escapeHtml(name)}”尚未连接</div>
        <p class="empty-hint">点击“连接会话”或直接按回车键连接；完成认证后，终端将显示真实的 Shell 输出；连接期间可随时切换标签，不会影响其他已有会话。</p>
        <div class="empty-actions">
          <button type="button" class="btn btn-accent" data-empty-action="connect">${icon("link", 14)} 连接会话</button>
        </div>
        <pre class="terminal-demo" aria-label="终端输出示例（非真实会话）"><span class="demo-muted"># 连接后将显示真实 Shell 输出，例如：</span>
<span class="demo-prompt">[root@server ~]#</span> hostname
server
<span class="demo-prompt">[root@server ~]#</span> pwd
/root
<span class="demo-prompt">[root@server ~]#</span> <span class="demo-cursor">▌</span></pre>
      </div>`;
  }

  private emptyWelcomeHtml(): string {
    return `
      <div class="terminal-empty-state welcome">
        <div class="welcome-illustration" aria-hidden="true">
          <span class="welcome-orbit welcome-orbit-a"></span>
          <span class="welcome-orbit welcome-orbit-b"></span>
          <span class="welcome-window">
            <span class="welcome-window-dots"><i></i><i></i><i></i></span>
            <span class="welcome-chevron">&gt;_</span>
          </span>
          <span class="welcome-cloud">${icon("logo", 26)}</span>
        </div>
        <h2>欢迎使用 SSH 终端</h2>
        <p class="empty-hint">从左侧选择主机或新建连接开始你的会话。</p>
        <div class="empty-actions">
          <button type="button" class="btn btn-accent" data-empty-action="quick-connect">${icon("link", 15)} 快速连接</button>
          <button type="button" class="btn btn-outline" data-empty-action="new-host">${icon("plus", 15)} 新建连接</button>
        </div>
      </div>`;
  }

  private fitActive(): void {
    const { key } = this.activeContext();
    if (!key) return;
    const runtime = this.runtimes.get(key);
    const live = this.live.get(key);
    if (!runtime || !live || !runtime.container.isConnected) return;
    try {
      runtime.fit.fit();
      const { cols, rows } = runtime.terminal;
      if (cols === runtime.cols && rows === runtime.rows) return;
      runtime.cols = cols;
      runtime.rows = rows;
      if (live.status === "connected" && live.sessionId) {
        void sshResize(live.sessionId, cols, rows).catch((value) => {
          this.reportError(describeInputError(normalizeError(value)));
        });
      }
    } catch {
      // 容器尚未完成布局时忽略，等待 ResizeObserver 下一次触发。
    }
  }

  // ---------------------------------------------------------------- 会话/连接

  private createRuntime(key: string): TerminalRuntime {
    const existing = this.runtimes.get(key);
    if (existing) return existing;
    const container = document.createElement("div");
    container.className = "xterm-container";
    container.dataset.sessionKey = key;
    const terminal = new Terminal({
      scrollback: 10000,
      fontFamily:
        'ui-monospace, "SF Mono", SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace',
      fontSize: 13,
      lineHeight: 1.28,
      cursorBlink: true,
      theme: TERMINAL_THEME,
      allowTransparency: false,
    });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(container);
    const findHost = document.createElement("div");
    findHost.className = "find-host";
    container.append(findHost);
    const findBar = new FindBarController(terminal, findHost, (message) =>
      this.reportStatus(message),
    );
    const runtime: TerminalRuntime = {
      terminal,
      fit,
      container,
      cols: 80,
      rows: 24,
      findBar,
      throttle: new OutputThrottle(),
      decoder: new TextDecoder("utf-8", { fatal: false }),
    };
    this.runtimes.set(key, runtime);
    this.wireTerminal(key, runtime);
    return runtime;
  }

  private wireTerminal(key: string, runtime: TerminalRuntime): void {
    const { terminal } = runtime;
    terminal.onData((data) => {
      void this.sendInput(key, data);
    });
    terminal.onTitleChange((title) => {
      const live = this.live.get(key);
      if (!live) return;
      live.remoteTitle = cleanRemoteTitle(title);
      this.renderSessionTabs();
      this.renderStatusArea();
    });
    terminal.attachCustomKeyEventHandler((event) => {
      const meta = event.metaKey || event.ctrlKey;
      if (runtime.findBar?.handleTerminalKey(event)) return false;
      if (event.type === "keydown" && isPlainEnterKey(event)) {
        if (this.connectOnEnterIfNotConnected(key)) return false;
      }
      if (event.type === "keydown" && isDuplicateSessionShortcut(event)) {
        void this.duplicateActiveSession();
        return false;
      }
      if (event.type === "keydown" && meta && event.key.toLowerCase() === "v") {
        void this.pasteInto(runtime);
        return false;
      }
      if (event.type === "keydown" && meta && event.key.toLowerCase() === "c") {
        const decision = classifyCopy(terminal.getSelection());
        if (decision.kind === "none") {
          if (terminal.hasSelection()) {
            this.reportStatus("所选内容为空或仅含空白，未复制");
            return false;
          }
          return true;
        }
        if (decision.kind === "confirm") {
          if (!window.confirm(copyConfirmMessage(decision.chars, decision.lines))) {
            this.reportStatus("已取消复制");
            return false;
          }
        }
        void navigator.clipboard
          .writeText(decision.text)
          .then(() => this.reportStatus("已复制所选内容"))
          .catch(() => this.reportError("复制失败"));
        return false;
      }
      return true;
    });
  }

  /** 广播工具栏：弹出 IP 节点选择菜单（当前 IP / 全部 IP / 关闭）。 */
  private async handleBroadcastTool(anchor: HTMLElement): Promise<void> {
    const currentHostId = this.activeContext().hostId;
    const currentAddress = currentHostId
      ? this.getHost(currentHostId)
        ? displayHostAddress(this.getHost(currentHostId)!.address)
        : currentHostId
      : "";
    const options = [
      ...(currentHostId
        ? [
            {
              label: `当前 IP：${currentAddress}（${this.connectedSessionCount(currentHostId)} 个已连接会话）`,
              icon: "server",
              checked: this.broadcastTarget?.hostId === currentHostId,
              onSelect: () => {
                this.setBroadcastTarget({ hostId: currentHostId });
                this.reportStatus(
                  `广播已开启：按 IP ${currentAddress} 节点广播（${this.connectedSessionCount(currentHostId)} 个已连接会话）`,
                );
              },
            },
          ]
        : []),
      {
        label: `全部 IP 节点（${this.connectedSessionCount("*")} 个已连接会话）`,
        icon: "broadcast",
        checked: this.broadcastTarget?.hostId === "*",
        onSelect: () => {
          this.setBroadcastTarget({ hostId: "*" });
          this.reportStatus(
            `广播已开启：按全部 IP 节点广播（${this.connectedSessionCount("*")} 个已连接会话）`,
          );
        },
      },
      {
        label: "关闭广播",
        icon: "close",
        checked: this.broadcastTarget === null,
        onSelect: () => {
          this.setBroadcastTarget(null);
          this.reportStatus("广播输入已关闭");
        },
      },
    ];
    openMenu(anchor, options);
  }

  private setBroadcastTarget(target: { hostId: string } | null): void {
    this.broadcastTarget = target;
    this.renderToolbar();
    this.renderStatusArea();
  }

  private connectedSessionCount(hostId: string): number {
    const ws = this.store.get();
    let count = 0;
    for (const [candidateHostId, sessions] of Object.entries(ws.sessionsByHost)) {
      if (hostId !== "*" && candidateHostId !== hostId) continue;
      for (const session of sessions) {
        if (this.live.get(sessionKey(candidateHostId, session.id))?.status === "connected") {
          count += 1;
        }
      }
    }
    return count;
  }

  private broadcastLabel(activeHostConnected: number): string {
    if (!this.broadcastTarget) return "";
    const target = this.broadcastTarget.hostId;
    if (target === "*") return `广播中 · 全部 IP · ${this.connectedSessionCount("*")} 会话`;
    const host = this.getHost(target);
    const address = host ? displayHostAddress(host.address) : target;
    const count = target === this.activeContext().hostId
      ? activeHostConnected
      : this.connectedSessionCount(target);
    return `广播中 · ${address} · ${count} 会话`;
  }

  /** 按 IP 节点广播：目标 IP 下全部已连接会话（或全部 IP 的全部已连接会话）。 */
  private async broadcastInput(data: string, fallbackSessionId: string): Promise<void> {
    const target = this.broadcastTarget!.hostId;
    const ws = this.store.get();
    let sent = 0;
    for (const [candidateHostId, sessions] of Object.entries(ws.sessionsByHost)) {
      if (target !== "*" && candidateHostId !== target) continue;
      for (const session of sessions) {
        const live = this.live.get(sessionKey(candidateHostId, session.id));
        if (live?.status === "connected" && live.sessionId) {
          await sshSendInput(live.sessionId, data);
          sent += 1;
        }
      }
    }
    if (sent === 0) await sshSendInput(fallbackSessionId, data);
  }

  private async sendInput(key: string, data: string): Promise<void> {
    const live = this.live.get(key);
    if (!live || live.status !== "connected" || !live.sessionId) {
      const status = live?.status ?? "idle";
      this.reportError(
        status === "disconnected" ? "会话已断开，请重新连接" : "会话尚未连接，无法发送输入",
      );
      return;
    }
    const hostId = key.split(":")[0]!;
    try {
      if (this.broadcastTarget) {
        await this.broadcastInput(data, live.sessionId);
      } else {
        await sshSendInput(live.sessionId, data);
      }
    } catch (value) {
      this.reportError(describeInputError(normalizeError(value)));
    }
  }

  private handleEvent(event: SshEvent): void {
    if (event.type !== "hostKeyUnknown" && event.type !== "hostKeyChanged") {
      if (!this.sessionIdToKey.has(event.sessionId)) {
        if (this.inflightKeys.length === 1) {
          // 单连接期间后端在返回 sessionId 之前就会发出状态/认证提示/输出事件；
          // 将它们归属到唯一在途连接，避免丢失首屏输出或交互式认证提示。
          this.sessionIdToKey.set(event.sessionId, this.inflightKeys[0]!);
        } else {
          const list = this.pendingEvents.get(event.sessionId) ?? [];
          list.push(event);
          if (list.length > 256) list.shift();
          this.pendingEvents.set(event.sessionId, list);
          return;
        }
      }
    }
    switch (event.type) {
      case "state": {
        const key = this.sessionIdToKey.get(event.sessionId);
        if (!key) return;
        const status: SessionLiveStatus =
          event.state === "connected"
            ? "connected"
            : event.state === "authenticating"
              ? "authenticating"
              : event.state === "connecting"
                ? "connecting"
                : "failed";
        this.setStatus(key, { status });
        this.renderChrome();
        if (key === this.activeContext().key) this.renderActiveViewport();
        break;
      }
      case "output": {
        const key = this.sessionIdToKey.get(event.sessionId);
        if (!key) return;
        const runtime = this.runtimes.get(key);
        if (!runtime) return;
        // 后端 emit_output 发送 base64 编码的 PTY 原始字节；必须先解码，
        // 再经流式 UTF-8 解码进入节流器，绝不可把 base64 文本直接写入 xterm。
        const decoded = decodeOutput(event.dataBase64);
        if (decoded.length === 0) return;
        runtime.throttle.push(runtime.decoder.decode(decoded, { stream: true }));
        let batch: string | null;
        let written = false;
        while ((batch = runtime.throttle.takeBatch(Date.now())) !== null) {
          const { text, osc52Blocked } = stripDangerousSequences(batch);
          if (osc52Blocked > 0) this.reportStatus(`已拦截 ${osc52Blocked} 个远端剪贴板请求`);
          runtime.terminal.write(truncateLongLine(text));
          written = true;
        }
        if (runtime.throttle.pendingCount() > 64) {
          const dropped = runtime.throttle.dropPendingForMemoryPressure();
          if (dropped > 0) this.reportStatus(`输出过快，已丢弃 ${dropped} 块待显示数据（连接保持）`);
        } else if (!written) {
          this.reportStatus("输出过快，正在节流显示（连接保持，数据继续接收）");
        }
        if (key === this.activeContext().key) runtime.findBar?.refreshSnapshot();
        break;
      }
      case "authPrompt": {
        const key = this.sessionIdToKey.get(event.sessionId);
        if (key) this.showAuthPromptDialog(key, event);
        break;
      }
      case "disconnected": {
        const key = this.sessionIdToKey.get(event.sessionId);
        if (!key) return;
        this.setStatus(key, {
          status: "disconnected",
          reason: event.reason,
          message: event.message,
        });
        this.renderChrome();
        if (key === this.activeContext().key) this.renderActiveViewport();
        break;
      }
      case "hostKeyUnknown":
      case "hostKeyChanged":
        break;
    }
  }

  private cleanupSession(key: string): void {
    const live = this.live.get(key);
    if (live?.sessionId) {
      const sessionId = live.sessionId;
      this.sessionIdToKey.delete(sessionId);
      if (live.status !== "disconnected") void sshDisconnect(sessionId).catch(() => {});
    }
    this.disposeRuntime(key);
    this.live.delete(key);
    if (this.dialogKey === key) {
      const dialog = this.root.querySelector<HTMLDialogElement>("#terminal-dialog");
      if (dialog?.open) dialog.close();
      this.dialogKey = null;
    }
  }

  private disposeRuntime(key: string): void {
    const runtime = this.runtimes.get(key);
    if (!runtime) return;
    runtime.findBar?.dispose();
    runtime.terminal.dispose();
    runtime.container.remove();
    this.runtimes.delete(key);
  }

  private async promptNewSession(hostIdArg?: string): Promise<void> {
    const hostId = hostIdArg ?? this.activeContext().hostId;
    if (!hostId) return;
    const sessions = this.store.get().sessionsByHost[hostId] ?? [];
    const name = await promptText({
      title: "新建子标签",
      label: "子标签名称",
      initial: nextSessionName(sessions),
      placeholder: "例如：标签1、标签2",
      confirmLabel: "创建并连接",
      maxLength: 64,
      hint: "每个子标签是一条独立的 SSH 连接；默认按“标签1、标签2…”命名，可自定义，同一主机下不可重名。",
      validate: (value) => {
        const checked = sanitizeSessionName(value);
        if (!checked.ok) return checked.message;
        return sessions.some((session) => session.name === checked.name)
          ? "同一主机下已存在同名子标签"
          : null;
      },
    });
    if (name === null) return;
    const session = this.store.addSession(hostId, name);
    this.connectSession(hostId, session.id);
  }

  /** 复制当前子标签为下一个默认名称（标签N），并自动连接（有保存密码则无需再输入）。 */
  private async duplicateActiveSession(): Promise<void> {
    const { hostId, sessionId } = this.activeContext();
    if (!hostId || !sessionId) {
      this.reportStatus("请先选择要复制的子标签");
      return;
    }
    const host = this.getHost(hostId);
    const sessions = this.store.get().sessionsByHost[hostId] ?? [];
    const source = sessions.find((entry) => entry.id === sessionId);
    if (!source) return;
    const name = nextSessionName(sessions);
    const created = this.store.addSession(hostId, name);
    this.connectSession(hostId, created.id);
    if (host?.hasSavedPassword) {
      this.reportStatus(`已复制为“${name}”，正在使用已保存密码连接…`);
    }
  }

  private dialog(): HTMLDialogElement {
    const element = this.root.querySelector<HTMLDialogElement>("#terminal-dialog");
    if (!element) throw new Error("missing terminal dialog");
    return element;
  }

  private openConnectDialog(hostId: string, sessionId: string): void {
    const host = this.getHost(hostId);
    if (!host) return;
    this.callbacks.onConnectStarted?.();
    const key = sessionKey(hostId, sessionId);
    this.dialogKey = key;
    this.clearStatus();
    const live = this.ensureLive(key);
    live.pendingAuth = null;
    if (live.status !== "connected" && live.status !== "disconnected") {
      live.status = "idle";
    }
    // 确保激活的是该会话，并准备终端运行时（连接开始后输出写入同一实例）。
    this.store.openSession(hostId, sessionId);
    if (!this.runtimes.get(key)) this.createRuntime(key);
    const runtime = this.runtimes.get(key)!;
    if (this.activeContext().key === key) this.fitActive();
    const sessionName = this.sessionName(hostId, sessionId);
    const dialog = this.dialog();
    dialog.innerHTML = `
      <form method="dialog" id="connect-form" class="connect-form">
        <h3>连接 ${escapeHtml(displayHostAddress(host.address))} · ${escapeHtml(sessionName)}</h3>
        <p class="dialog-sub">${escapeHtml(host.username)}@${escapeHtml(displayHostAddress(host.address))}:${host.port} · 密码仅在本机加密保存（不使用系统钥匙串）或本次运行内存中</p>
        <label>认证方式
          <select id="auth-method">
            <option value="password">密码</option>
            <option value="key_reference">私钥文件</option>
            <option value="agent">SSH Agent</option>
            <option value="keyboard_interactive">交互式 / MFA</option>
          </select>
        </label>
        <div id="auth-fields">${authFieldsHtml("password", host)}</div>
        <p id="connect-error" class="connect-error" role="alert"></p>
        <menu>
          <button id="connect-cancel" type="button" value="cancel">取消</button>
          <button id="connect-submit" type="submit" value="connect" class="btn btn-primary">连接</button>
        </menu>
      </form>`;
    const method = dialog.querySelector<HTMLSelectElement>("#auth-method")!;
    const fields = dialog.querySelector<HTMLElement>("#auth-fields")!;
    const wireFields = (): void => wireAuthFields(dialog);
    wireFields();
    method.addEventListener("change", () => {
      fields.innerHTML = authFieldsHtml(method.value, host);
      wireFields();
    });
    dialog.querySelector<HTMLButtonElement>("#connect-cancel")!.addEventListener("click", () => {
      dialog.close();
      this.onConnectCancelled(key);
    });
    dialog.querySelector<HTMLFormElement>("#connect-form")!.addEventListener("submit", (submit) => {
      submit.preventDefault();
      const attempt = readConnectAttempt(dialog, host);
      if (!attempt) {
        const error = dialog.querySelector<HTMLElement>("#connect-error");
        if (error) error.textContent = "请填写所选认证方式所需的凭据";
        return;
      }
      void this.beginConnect(hostId, sessionId, attempt, dialog);
    });
    dialog.showModal();
    dialog.querySelector<HTMLElement>("#auth-fields input")?.focus();
  }

  /** 打开运行时并开始一次连接尝试（对话框可为空，用于已保存密码/创建后自动连接）。 */
  private async beginConnect(
    hostId: string,
    sessionId: string,
    attempt: ConnectAttempt,
    dialog: HTMLDialogElement | null,
  ): Promise<void> {
    this.callbacks.onConnectStarted?.();
    const host = this.getHost(hostId);
    if (!host) return;
    const key = sessionKey(hostId, sessionId);
    this.store.openSession(hostId, sessionId);
    if (!this.runtimes.get(key)) this.createRuntime(key);
    const runtime = this.runtimes.get(key)!;
    if (this.activeContext().key === key) this.fitActive();
    if (dialog) this.dialogKey = key;
    await this.startConnect(key, host, runtime, dialog, attempt);
  }

  /** 复用本机已保存或本次运行记住的密码直接连接；没有时退回连接对话框。 */
  private beginSavedPasswordConnect(hostId: string, sessionId: string): void {
    const host = this.getHost(hostId);
    if (!host) return;
    if (!host.hasSavedPassword) {
      this.openConnectDialog(hostId, sessionId);
      return;
    }
    void this.beginConnect(
      hostId,
      sessionId,
      {
        auth: { method: "password", password: "" },
        useSavedPassword: true,
        savePassword: false,
      },
      null,
    );
  }

  private async startConnect(
    key: string,
    host: HostView,
    runtime: TerminalRuntime,
    dialog: HTMLDialogElement | null,
    attempt: ConnectAttempt,
  ): Promise<void> {
    this.clearStatus();
    this.setStatus(key, {
      status: "connecting",
      message: "",
      reason: "",
      pendingAuth: null,
    });
    this.renderChrome();
    if (this.activeContext().key === key) this.renderActiveViewport();
    const errorBox = dialog?.querySelector<HTMLElement>("#connect-error") ?? null;
    if (errorBox) errorBox.textContent = "连接中…";
    const submit = dialog?.querySelector<HTMLButtonElement>("#connect-submit") ?? null;
    if (submit) submit.disabled = true;
    this.inflightKeys.push(key);
    try {
      const sessionId = await sshConnect({
        hostId: host.id,
        auth: attempt.useSavedPassword
          ? { method: "password", password: "" }
          : attempt.auth,
        cols: runtime.terminal.cols || 80,
        rows: runtime.terminal.rows || 24,
        colors256: TERMINAL_SUPPORTS_256_COLOR,
        useSavedPassword: attempt.useSavedPassword,
      });
      this.sessionIdToKey.set(sessionId, key);
      const live = this.ensureLive(key);
      live.sessionId = sessionId;
      live.status = "connected";
      live.message = "";
      live.reason = "";
      live.pendingAuth = null;
      if (dialog?.open) dialog.close();
      if (dialog) this.dialogKey = null;
      this.emitStatuses();
      this.renderChrome();
      if (this.activeContext().key === key) {
        this.renderActiveViewport();
        this.fitActive();
        runtime.terminal.focus();
      }
      // 重放连接返回前暂存的事件（如首屏输出/状态/认证提示）。
      const buffered = this.pendingEvents.get(sessionId);
      if (buffered) {
        this.pendingEvents.delete(sessionId);
        for (const bufferedEvent of buffered) this.handleEvent(bufferedEvent);
      }
      // 连接成功后再决定保存/清除密码：只保存用户明确勾选的密码；若用户输入了
      // 新密码但未勾选保存，则清除旧的已保存密码，避免下次继续使用过期密码。
      // 密码保存到本机加密文件（不使用系统钥匙串）；后端同时记住本次运行密码。
      if (
        !attempt.useSavedPassword &&
        attempt.auth.method === "password" &&
        attempt.auth.password
      ) {
        try {
          if (attempt.savePassword) {
            await saveHostPassword(host.id, attempt.auth.password);
            host.hasSavedPassword = true;
            this.statusNote = "连接成功；密码已保存到本机（加密存储，不使用系统钥匙串）";
            this.statusKind = "info";
          } else if (host.hasSavedPassword) {
            await deleteHostPassword(host.id);
            host.hasSavedPassword = false;
            this.statusNote = "连接成功；已清除本机保存的密码";
            this.statusKind = "info";
          } else {
            // 未勾选保存：仅本次运行内存记住（后端已缓存），重连仍可自动复用。
            host.hasSavedPassword = true;
          }
          this.callbacks.onHostsChanged();
        } catch (saveError) {
          // 保存失败不否定已成功的连接；后端会话密码仍可用于本次运行重连。
          host.hasSavedPassword = true;
          this.callbacks.onHostsChanged();
          this.statusNote = `连接成功，但保存/清除密码失败：${describeConnectError(normalizeError(saveError))}`;
          this.statusKind = "error";
        }
      } else if (attempt.useSavedPassword) {
        host.hasSavedPassword = true;
      }
      this.renderChrome();
    } catch (value) {
      const error = normalizeError(value);
      // 连接失败：清除本次连接早期事件建立的 sessionId 映射（尚未成功返回）。
      if (!this.live.get(key)?.sessionId) {
        for (const [mappedSession, mappedKey] of [...this.sessionIdToKey]) {
          if (mappedKey === key) this.sessionIdToKey.delete(mappedSession);
        }
      }
      if (error.code === "host_key_unknown" && error.hostKey) {
        this.ensureLive(key).pendingAuth = attempt;
        this.showHostKeyDialog(key, host, error, "unknown");
        return;
      }
      if (error.code === "host_key_changed" && error.hostKey) {
        this.ensureLive(key).pendingAuth = attempt;
        this.showHostKeyDialog(key, host, error, "changed");
        return;
      }
      this.setStatus(key, { status: "failed", message: error.message });
      this.renderChrome();
      if (errorBox) {
        const message = document.createElement("span");
        message.textContent = describeConnectError(error);
        errorBox.replaceChildren(message, createLogLinkButton());
        if (submit) submit.disabled = false;
      } else {
        if (dialog?.open) dialog.close();
        if (dialog) this.dialogKey = null;
        this.reportError(describeConnectError(error));
        const box = this.dialog().querySelector<HTMLElement>("#connect-error");
        if (box && dialog?.open) {
          const message = document.createElement("span");
          message.textContent = describeConnectError(error);
          box.replaceChildren(message, createLogLinkButton());
        }
      }
      // 已保存密码不可用/验证失败：不自动循环重试，打开连接对话框让用户输入
      // 新密码（后端已清除该主机的过期密码）。
      if (
        attempt.useSavedPassword &&
        (error.code === "no_saved_password" ||
          error.code === "credential_unavailable" ||
          error.code === "authentication_failed")
      ) {
        host.hasSavedPassword = false;
        const sessionId = key.split(":")[1] ?? "";
        this.openConnectDialog(host.id, sessionId);
        const box = this.dialog().querySelector<HTMLElement>("#connect-error");
        if (box) {
          const message = document.createElement("span");
          message.textContent =
            error.code === "authentication_failed"
              ? "已保存密码验证失败（已清除），请重新输入密码"
              : "已保存密码不可用，请重新输入密码";
          box.replaceChildren(message, createLogLinkButton());
        }
      }
    } finally {
      this.inflightKeys = this.inflightKeys.filter((entry) => entry !== key);
      if (this.inflightKeys.length === 0) this.pendingEvents.clear();
    }
  }

  private showHostKeyDialog(
    key: string,
    host: HostView,
    error: ReturnType<typeof normalizeError>,
    mode: "unknown" | "changed",
  ): void {
    const details = error.hostKey!;
    const dialog = this.dialog();
    this.dialogKey = key;
    const address = displayHostAddress(details.address);
    if (mode === "unknown") {
      dialog.innerHTML = `
        <div class="hostkey-dialog">
          <h3>首次连接：确认主机指纹</h3>
          <p>无法验证 ${escapeHtml(address)}:${details.port} 的主机身份。</p>
          <p>密钥类型：<code>${escapeHtml(details.algorithm ?? "")}</code></p>
          <p>SHA-256 指纹：<code class="fingerprint">${escapeHtml(details.fingerprint ?? "")}</code></p>
          <p class="hostkey-warn">请通过可信渠道核对该指纹后再信任；确认前不会建立会话。</p>
          <menu>
            <button id="hostkey-cancel" type="button">取消</button>
            <button id="hostkey-trust" type="button" class="btn btn-primary">信任并连接</button>
          </menu>
        </div>`;
      dialog.querySelector<HTMLButtonElement>("#hostkey-cancel")!.addEventListener("click", () => {
        dialog.close();
        this.onConnectCancelled(key);
      });
      dialog.querySelector<HTMLButtonElement>("#hostkey-trust")!.addEventListener("click", () => {
        void hostKeyTrust({
          address: details.address,
          port: details.port,
          algorithm: details.algorithm ?? "",
          fingerprint: details.fingerprint ?? "",
        })
          .then(() => {
            const pending = this.live.get(key)?.pendingAuth ?? null;
            this.ensureLive(key).pendingAuth = null;
            const runtime = this.runtimes.get(key);
            if (pending && runtime) {
              dialog.close();
              void this.startConnect(key, host, runtime, dialog, pending);
            } else {
              dialog.close();
              this.openConnectDialog(host.id, key.split(":")[1]!);
            }
          })
          .catch((value) => {
            const trustError = normalizeError(value);
            const warn = dialog.querySelector<HTMLElement>(".hostkey-warn");
            if (warn) {
              warn.replaceChildren(
                document.createTextNode(`信任失败：${trustError.message}`),
                createLogLinkButton(),
              );
            }
          });
      });
    } else {
      dialog.innerHTML = `
        <div class="hostkey-dialog">
          <h3>警告：主机密钥已变更</h3>
          <p>${escapeHtml(address)}:${details.port} 的主机密钥与已保存的不一致，连接已阻断。</p>
          <p>已保存：<code>${escapeHtml(details.storedAlgorithm ?? "")}</code>
             <code class="fingerprint">${escapeHtml(details.storedFingerprint ?? "")}</code></p>
          <p>本次呈现：<code>${escapeHtml(details.algorithm ?? "")}</code>
             <code class="fingerprint">${escapeHtml(details.fingerprint ?? "")}</code></p>
          <p class="hostkey-warn">如果确认服务器合法更换了密钥，可忘记旧密钥后重新确认；否则请勿继续（可能是中间人攻击）。</p>
          <menu>
            <button id="hostkey-cancel" type="button">取消</button>
            <button id="hostkey-forget" type="button" class="btn btn-danger">忘记旧密钥并重新确认</button>
          </menu>
        </div>`;
      dialog.querySelector<HTMLButtonElement>("#hostkey-cancel")!.addEventListener("click", () => {
        dialog.close();
        this.onConnectCancelled(key);
      });
      dialog.querySelector<HTMLButtonElement>("#hostkey-forget")!.addEventListener("click", () => {
        void hostKeyForget(details.address, details.port)
          .then(() => {
            dialog.close();
            this.ensureLive(key).pendingAuth = null;
            this.openConnectDialog(host.id, key.split(":")[1]!);
          })
          .catch((value) => {
            const forgetError = normalizeError(value);
            const warn = dialog.querySelector<HTMLElement>(".hostkey-warn");
            if (warn) {
              warn.replaceChildren(
                document.createTextNode(`操作失败：${forgetError.message}`),
                createLogLinkButton(),
              );
            }
          });
      });
    }
    dialog.showModal();
  }

  private onConnectCancelled(key: string): void {
    const live = this.live.get(key);
    if (!live || live.status === "connected") return;
    live.status = "idle";
    live.message = "";
    live.reason = "";
    live.pendingAuth = null;
    this.emitStatuses();
    this.renderChrome();
    if (this.activeContext().key === key) this.renderActiveViewport();
  }

  private showAuthPromptDialog(
    key: string,
    event: Extract<SshEvent, { type: "authPrompt" }>,
  ): void {
    const dialog = this.dialog();
    this.dialogKey = key;
    dialog.innerHTML = `
      <form method="dialog" id="prompt-form" class="prompt-form">
        <h3>${escapeHtml(event.name || "服务器认证")}</h3>
        ${event.instructions ? `<p>${escapeHtml(event.instructions)}</p>` : ""}
        ${event.prompts
          .map(
            (prompt, index) => `
          <label>${escapeHtml(prompt.prompt)}
            <input name="response-${index}" type="${prompt.echo ? "text" : "password"}"
                   autocomplete="off" data-echo="${prompt.echo}" />
          </label>`,
          )
          .join("")}
        <menu>
          <button id="prompt-cancel" type="button" value="cancel">取消</button>
          <button type="submit" value="submit" class="btn btn-primary">提交</button>
        </menu>
      </form>`;
    dialog.querySelector<HTMLButtonElement>("#prompt-cancel")!.addEventListener("click", () => {
      dialog.close();
      void sshAuthRespond(event.sessionId, []).catch(() => {});
      this.reportStatus("已取消认证提示");
    });
    dialog.querySelector<HTMLFormElement>("#prompt-form")!.addEventListener("submit", (submit) => {
      submit.preventDefault();
      const responses = event.prompts.map(
        (_prompt, index) =>
          dialog.querySelector<HTMLInputElement>(`[name="response-${index}"]`)!.value,
      );
      void sshAuthRespond(event.sessionId, responses)
        .then(() => dialog.close())
        .catch((value) => {
          this.reportError(describeInputError(normalizeError(value)));
        });
    });
    dialog.showModal();
    dialog.querySelector<HTMLElement>("input")?.focus();
  }

  // ---------------------------------------------------------------- 工具栏动作

  private async handleTool(tool: string, anchor: HTMLElement): Promise<void> {
    const { hostId, sessionId, key } = this.activeContext();
    switch (tool) {
      case "reconnect":
        await this.reconnectActive();
        break;
      case "new-session":
        await this.promptNewSession();
        break;
      case "sftp":
        if (hostId) this.callbacks.onRequestSftp(hostId);
        break;
      case "broadcast": {
        await this.handleBroadcastTool(anchor);
        break;
      }
      case "copy":
        await this.copySelection();
        break;
      case "paste":
        await this.pasteFromClipboard();
        break;
      case "find": {
        const runtime = key ? this.runtimes.get(key) : undefined;
        if (runtime?.findBar) runtime.findBar.show();
        else this.reportStatus("没有可搜索的终端会话");
        break;
      }
      case "clear": {
        const runtime = key ? this.runtimes.get(key) : undefined;
        if (runtime) {
          runtime.terminal.clear();
          this.reportStatus("已清空终端显示（不影响远端会话）");
        }
        break;
      }
      case "more":
        this.openMoreMenu(anchor);
        break;
      default:
        break;
    }
    void sessionId;
  }

  private openMoreMenu(anchor: HTMLElement): void {
    const { hostId, sessionId, key } = this.activeContext();
    if (!hostId) return;
    const live = key ? this.live.get(key) : undefined;
    const connected = live?.status === "connected" || isBusyStatus(live?.status ?? "idle");
    openMenu(anchor, [
      {
        label: "断开当前连接",
        icon: "disconnect",
        disabled: !connected,
        onSelect: () => void this.disconnectActive(),
      },
      {
        label: `复制当前子标签（${duplicateSessionShortcutLabel()}）`,
        icon: "copy",
        disabled: !sessionId,
        onSelect: () => void this.duplicateActiveSession(),
      },
      {
        label: "关闭当前会话",
        icon: "close",
        disabled: !sessionId,
        onSelect: () => {
          if (sessionId) void this.requestCloseSession(hostId, sessionId);
        },
      },
      { label: "", separator: true, onSelect: () => undefined },
      {
        label: "关闭主机工作区",
        icon: "close",
        onSelect: () => void this.requestCloseHost(hostId),
      },
      {
        label: "设置与帮助",
        icon: "settings",
        onSelect: () => this.callbacks.onOpenSettings(),
      },
    ]);
  }

  /**
   * 未连接（尚未连接 / 已断开 / 连接失败）时按回车连接当前子标签；不拦截已连接
   * 终端的回车输入，不影响对话框/输入框/查找栏/按钮。xterm 与 document 两个
   * 处理器都可能命中，用防重入标记避免一次回车触发两次连接；真实连接放在微任务
   * 里，避免在 xterm 事件回调中同步销毁自身运行时。
   */
  private connectOnEnterIfNotConnected(explicitKey?: string): boolean {
    const { hostId, sessionId, key } = this.activeContext();
    if (!hostId || !sessionId || !key) return false;
    if (explicitKey && explicitKey !== key) return false;
    const live = this.live.get(key);
    const status = live?.status ?? "idle";
    if (status === "connected" || isBusyStatus(status)) return false;
    if (this.enterReconnectGuard) return true;
    this.enterReconnectGuard = true;
    // 延迟到当前键盘事件处理结束后再连接。
    setTimeout(() => {
      this.enterReconnectGuard = false;
      const current = this.activeContext();
      if (!current.hostId || !current.sessionId || !current.key) return;
      const currentLive = this.live.get(current.key);
      const currentStatus = currentLive?.status ?? "idle";
      if (currentStatus === "connected" || isBusyStatus(currentStatus)) return;
      this.resetSessionRuntime(current.key);
      if (this.getHost(current.hostId)?.hasSavedPassword) {
        this.beginSavedPasswordConnect(current.hostId, current.sessionId);
      } else {
        this.openConnectDialog(current.hostId, current.sessionId);
      }
    }, 0);
    return true;
  }

  private async reconnectActive(): Promise<void> {
    const { hostId, sessionId, key } = this.activeContext();
    if (!hostId || !sessionId || !key) return;
    const live = this.live.get(key);
    if (live && (live.status === "connected" || isBusyStatus(live.status))) {
      const confirmed = await confirmAction({
        title: "重新连接",
        message: `重新连接会话“${this.sessionName(hostId, sessionId)}”？`,
        detail: "将断开当前连接并重新认证；终端内容会清空，其他会话不受影响。",
        confirmLabel: "重新连接",
      });
      if (!confirmed) return;
    }
    this.resetSessionRuntime(key);
    if (this.getHost(hostId)?.hasSavedPassword) this.beginSavedPasswordConnect(hostId, sessionId);
    else this.openConnectDialog(hostId, sessionId);
  }

  private resetSessionRuntime(key: string): void {
    const live = this.live.get(key);
    if (live?.sessionId) {
      this.sessionIdToKey.delete(live.sessionId);
      if (live.status !== "disconnected") void sshDisconnect(live.sessionId).catch(() => {});
    }
    this.disposeRuntime(key);
    if (live) {
      live.sessionId = null;
      live.status = "idle";
      live.message = "";
      live.reason = "";
      live.remoteTitle = "";
      live.pendingAuth = null;
    }
    if (this.mountedKey === key) this.mountedKey = null;
    this.emitStatuses();
    this.renderChrome();
  }

  private async disconnectActive(): Promise<void> {
    const { key } = this.activeContext();
    if (!key) return;
    const live = this.live.get(key);
    if (!live || !live.sessionId) return;
    if (live.status !== "connected" && !isBusyStatus(live.status)) return;
    const confirmed = await confirmAction({
      title: "断开连接",
      message: "断开当前会话？",
      detail: "终端内容将保留以便查看；不会自动重连，可稍后点击“重新连接”。",
      confirmLabel: "断开连接",
    });
    if (!confirmed) return;
    const sessionId = live.sessionId;
    try {
      await sshDisconnect(sessionId);
    } catch {
      // 即使断开调用失败，也把本地展示标记为断开，避免误导为仍连接。
    }
    const current = this.live.get(key);
    if (current) {
      current.status = "disconnected";
      current.reason = "user_initiated";
      current.message = "已由用户断开";
    }
    this.emitStatuses();
    this.renderChrome();
    if (this.activeContext().key === key) this.renderActiveViewport();
  }

  private async copySelection(): Promise<void> {
    const { key } = this.activeContext();
    const runtime = key ? this.runtimes.get(key) : undefined;
    if (!runtime) {
      this.reportStatus("没有可复制的终端内容");
      return;
    }
    const terminal = runtime.terminal;
    const decision = classifyCopy(terminal.getSelection());
    if (decision.kind === "none") {
      if (terminal.hasSelection()) this.reportStatus("所选内容为空或仅含空白，未复制");
      else this.reportStatus("请先选中要复制的文本");
      return;
    }
    if (decision.kind === "confirm") {
      if (!window.confirm(copyConfirmMessage(decision.chars, decision.lines))) {
        this.reportStatus("已取消复制");
        return;
      }
    }
    try {
      await navigator.clipboard.writeText(decision.text);
      this.reportStatus("已复制所选内容");
    } catch {
      this.reportError("复制失败");
    }
  }

  private async pasteFromClipboard(): Promise<void> {
    const { key } = this.activeContext();
    const runtime = key ? this.runtimes.get(key) : undefined;
    if (!runtime) {
      this.reportStatus("没有可粘贴的终端会话");
      return;
    }
    await this.pasteInto(runtime);
  }

  private async pasteInto(runtime: TerminalRuntime): Promise<void> {
    try {
      const text = await navigator.clipboard.readText();
      const decision = classifyPaste(text);
      const doPaste = (): void => runtime.terminal.paste(text);
      if (decision.kind === "paste") {
        doPaste();
        return;
      }
      if (window.confirm(pasteConfirmMessage(decision.lines, decision.chars))) doPaste();
      else this.reportStatus("已取消粘贴");
    } catch {
      this.reportError("无法读取剪贴板（权限或系统限制）");
    }
  }

  // ---------------------------------------------------------------- 关闭/删除

  private async requestCloseSession(hostId: string, sessionId: string): Promise<void> {
    const key = sessionKey(hostId, sessionId);
    const live = this.live.get(key);
    const active = live?.status === "connected" || isBusyStatus(live?.status ?? "idle");
    if (active) {
      const confirmed = await confirmAction({
        title: "关闭会话",
        message: `关闭会话“${this.sessionName(hostId, sessionId)}”？`,
        detail: "连接将结束且不会自动重连；会话定义与历史配置保留在左侧，可再次打开重新连接。",
        confirmLabel: "关闭会话",
        danger: true,
      });
      if (!confirmed) return;
    }
    this.cleanupSession(key);
    this.store.removeSession(hostId, sessionId);
    // 删除该主机最后一个子标签后关闭主机工作区，避免残留空标签/空窗口。
    if ((this.store.get().sessionsByHost[hostId] ?? []).length === 0) {
      this.store.closeHost(hostId);
    }
    this.emitStatuses();
    this.renderChrome();
    this.renderActiveViewport();
  }

  private async requestCloseHost(hostId: string): Promise<void> {
    const ws = this.store.get();
    const sessions = ws.sessionsByHost[hostId] ?? [];
    const activeCount = sessions.filter((session) => {
      const status = this.live.get(sessionKey(hostId, session.id))?.status ?? "idle";
      return status === "connected" || isBusyStatus(status);
    }).length;
    if (activeCount > 0) {
      const host = this.getHost(hostId);
      const address = host ? displayHostAddress(host.address) : hostId;
      const confirmed = await confirmAction({
        title: "关闭主机工作区",
        message: `关闭 ${address} 的工作区？`,
        detail: `该主机有 ${activeCount} 个活动会话，关闭将断开连接且不会自动重连；会话定义与配置保留在左侧。`,
        confirmLabel: "关闭工作区",
        danger: true,
      });
      if (!confirmed) return;
    }
    for (const session of sessions) {
      const key = sessionKey(hostId, session.id);
      this.cleanupSession(key);
    }
    this.store.closeHost(hostId);
    this.emitStatuses();
    this.renderChrome();
    this.renderActiveViewport();
  }
}

function aggregateStatus(statuses: SessionLiveStatus[]): SessionLiveStatus {
  if (statuses.includes("connected")) return "connected";
  if (statuses.some((status) => isBusyStatus(status))) return "connecting";
  if (statuses.includes("failed")) return "failed";
  if (statuses.includes("disconnected")) return "disconnected";
  return "idle";
}

function cleanRemoteTitle(raw: string, maxLen = 64): string {
  let text = raw.replace(/\u001b\][^\u0007\u001b]*(?:\u0007|\u001b\\)/g, "");
  text = text.replace(/[\u0000-\u001f\u007f-\u009f]/g, "");
  text = text.replace(/\]?[01]\d;/g, "");
  return text.length > maxLen ? text.slice(0, maxLen) : text;
}

function authFieldsHtml(method: string, host: HostView): string {
  switch (method) {
    case "password":
      return `
        ${
          host.hasSavedPassword
            ? `<label class="checkbox-row"><input id="auth-use-saved" type="checkbox" checked /><span>使用已保存的密码（本机加密）</span></label>`
            : ""
        }
        <label>密码 <input id="auth-password" type="password" autocomplete="off" placeholder="${
          host.hasSavedPassword
            ? "已保存的密码（取消勾选可输入新密码）"
            : "仅用于本次连接；勾选保存后写入本机加密文件"
        }" ${host.hasSavedPassword ? "disabled" : ""} /></label>
        <label class="checkbox-row"><input id="auth-save-password" type="checkbox" checked /><span>保存密码到本机（加密存储，不使用系统钥匙串；下次自动连接）</span></label>`;
    case "key_reference":
      return `
        <label>私钥路径 <input id="auth-key-path" type="text" autocomplete="off"
               placeholder="例如：~/.ssh/id_ed25519" /></label>
        <label>解锁口令（可选） <input id="auth-passphrase" type="password" autocomplete="off" /></label>`;
    case "agent":
      return `<p class="auth-hint">将使用本机 SSH Agent（SSH_AUTH_SOCK / Pageant）。</p>`;
    case "keyboard_interactive":
      return `<p class="auth-hint">服务器将发送交互式提示（如 MFA 验证码），逐条回答。</p>`;
    default:
      return "";
  }
}

/** 切换“使用已保存的密码”时启用/禁用密码输入框与保存选项。 */
function wireAuthFields(dialog: HTMLDialogElement): void {
  const useSaved = dialog.querySelector<HTMLInputElement>("#auth-use-saved");
  const password = dialog.querySelector<HTMLInputElement>("#auth-password");
  const save = dialog.querySelector<HTMLInputElement>("#auth-save-password");
  if (!useSaved || !password) return;
  const sync = (): void => {
    password.disabled = useSaved.checked;
    if (useSaved.checked) password.value = "";
    else password.focus();
    if (save) {
      // 取消勾选“使用已保存的密码”后保留“保存密码”的默认勾选，便于输入新密码后继续保存。
      save.disabled = useSaved.checked;
    }
  };
  useSaved.addEventListener("change", sync);
  sync();
}

function readConnectAttempt(dialog: HTMLDialogElement, host: HostView): ConnectAttempt | null {
  const method = dialog.querySelector<HTMLSelectElement>("#auth-method")!.value;
  switch (method) {
    case "password": {
      const useSaved =
        host.hasSavedPassword &&
        (dialog.querySelector<HTMLInputElement>("#auth-use-saved")?.checked ?? false);
      if (useSaved) {
        return {
          auth: { method: "password", password: "" },
          useSavedPassword: true,
          savePassword: false,
        };
      }
      const password = dialog.querySelector<HTMLInputElement>("#auth-password")?.value ?? "";
      if (!password) return null;
      return {
        auth: { method: "password", password },
        useSavedPassword: false,
        savePassword:
          dialog.querySelector<HTMLInputElement>("#auth-save-password")?.checked ?? false,
      };
    }
    case "key_reference": {
      const keyPath = dialog.querySelector<HTMLInputElement>("#auth-key-path")?.value ?? "";
      if (!keyPath) return null;
      const passphrase =
        dialog.querySelector<HTMLInputElement>("#auth-passphrase")?.value || undefined;
      return {
        auth: { method: "key_reference", keyPath, passphrase },
        useSavedPassword: false,
        savePassword: false,
      };
    }
    case "agent":
      return { auth: { method: "agent" }, useSavedPassword: false, savePassword: false };
    case "keyboard_interactive":
      return {
        auth: { method: "keyboard_interactive" },
        useSavedPassword: false,
        savePassword: false,
      };
    default:
      return null;
  }
}

function createLogLinkButton(): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "log-link-button";
  button.textContent = "查看本地错误日志";
  button.addEventListener("click", (event) => {
    event.stopPropagation();
    void openLogViewer();
  });
  return button;
}
