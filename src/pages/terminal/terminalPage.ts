//! 终端页面（PRD §7.1 / 阶段 5 起步）：主机标签 + 终端子标签 + xterm.js
//! 渲染 + 连接/认证 + 主机指纹确认。所有 IPC 经 services/tauri_api/ssh.ts。
//!
//! 硬规则落地：
//! - 关闭活动终端先确认；关最后一个主机标签回主页，应用不退出（RT-07-03）；
//! - 断连保留内容并显示原因，绝不自动重连（RT-06-07）；
//! - 未知指纹先确认、变更指纹阻断，绝不自动替换（RT-06-05）；
//! - 远端标题只改子标签并清洗限长（RT-07-05）；
//! - 秘密只存在于连接对话框内存中，不写日志/localStorage。
//! - 复制只复制明确选区：原样保留空白/换行、大选择确认、无选择交给 ^C（RT-09-01~03）；
//! - 连接/认证/输入/复制等错误状态显示“查看本地错误日志”入口，正常状态不显示（RT-11-20）。

import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import type { HostView } from "../../services/tauri_api/hosts";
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
  addTerminalTab,
  closeHostTab,
  closeTerminalTab,
  findTab,
  markDisconnected,
  openHostTab,
  reorderTerminalTabs,
  setTabStatus,
  setTabTitle,
  type HostTab,
  type TerminalTab,
} from "../../stores/terminalTabs";
import {
  classifyPaste,
  decodeOutput,
  describeConnectError,
  describeInputError,
  pasteConfirmMessage,
} from "../../stores/terminalInput";
import { classifyCopy, copyConfirmMessage } from "../../stores/clipboardPolicy";
import { openLogViewer } from "../recovery/logViewer";

/** 每个子标签持有的运行时资源（xterm 实例 + 事件解绑）。 */
interface TerminalRuntime {
  terminal: Terminal;
  fit: FitAddon;
  container: HTMLElement;
  /** 估算/记忆的行列，连接时与 resize 时使用。 */
  cols: number;
  rows: number;
  /** 每子标签独立查找栏（RT-08-10/17）。 */
  findBar?: FindBarController;
  /** 输出节流器（RT-07-21/22）：洪泛时合并批次并丢弃显示缓存。 */
  throttle: OutputThrottle;
  /** 容器尺寸监听；dispose 时必须断开，避免已销毁标签继续触发 fit（泄漏修复）。 */
  resizeObserver?: ResizeObserver;
}

/**
 * 终端能力：xterm.js 6.0 渲染器支持 256 色调色板（RT-07-08）。
 * 集中定义为常量以便未来在受限环境（如降级渲染器）下单点切换。
 */
const TERMINAL_SUPPORTS_256_COLOR = true;

export class TerminalPage {
  private hosts: HostTab[] = [];
  private activeTabId: string | null = null;
  private runtimes = new Map<string, TerminalRuntime>();
  private pendingAuth: { tabId: string; host: HostView; auth: ConnectAuth } | null = null;
  private unlisten: (() => void) | null = null;
  private readonly root: HTMLElement;
  private onExit: () => void;
  private view: HostView[] = [];

  constructor(root: HTMLElement, hostListView: HostView[], onExit: () => void) {
    this.root = root;
    this.view = hostListView;
    this.onExit = onExit;
  }

  /** 初始化：渲染骨架并订阅后端事件。 */
  async init(): Promise<void> {
    this.renderShell();
    this.unlisten = await listenSshEvents((event) => this.handleEvent(event));
    this.renderHostTabs();
    this.renderActiveTerminal();
  }

  /** 释放全部资源（页面卸载）。 */
  dispose(): void {
    this.unlisten?.();
    this.unlisten = null;
    for (const [tabId] of this.runtimes) {
      this.disposeRuntime(tabId);
    }
  }

  /** 主机列表数据刷新（连接入口按钮由主机列表页触发此方法）。 */
  setHosts(view: HostView[]): void {
    this.view = view;
  }

  /** 外部入口：为指定主机打开终端并弹出连接对话框。 */
  openConnectDialog(host: HostView): void {
    const hosts = openHostTab(this.hosts, host.id, host.name);
    if (hosts === this.hosts) {
      // 已有主机标签：新增子标签（复制终端 = 新独立会话）。
      this.hosts = addTerminalTab(this.hosts, host.id, host.name);
    } else {
      this.hosts = hosts;
    }
    const found = this.hosts
      .find((entry) => entry.id === host.id)
      ?.terminals.at(-1);
    if (found) {
      this.activeTabId = found.id;
      this.renderHostTabs();
      this.renderActiveTerminal();
    }
    this.showConnectDialog(host);
  }

  // ---------------------------------------------------------------- 事件

  private handleEvent(event: SshEvent): void {
    switch (event.type) {
      case "state": {
        const tabId = this.tabIdBySession(event.sessionId);
        if (!tabId) return;
        const status =
          event.state === "connected"
            ? ("connected" as const)
            : event.state === "authenticating"
              ? ("authenticating" as const)
              : event.state === "connecting"
                ? ("connecting" as const)
                : ("failed" as const);
        this.hosts = setTabStatus(this.hosts, tabId, status, event.sessionId);
        this.renderHostTabs();
        break;
      }
      case "output": {
        const tabId = this.tabIdBySession(event.sessionId);
        if (!tabId) return;
        const runtime = this.runtimes.get(tabId);
        if (!runtime) return;
        // 1) 始终接收：进节流器的待渲染队列（不丢 SSH 数据，RT-07-21）。
        runtime.throttle.push(event.dataBase64);
        // 2) 节流写出：窗口内限额，超限继续接收（RT-07-21）。
        let batch: string | null;
        let written = false;
        while ((batch = runtime.throttle.takeBatch(Date.now())) !== null) {
          // 3) 危险序列剥离 + OSC 52 防护（RT-07-12/13）。
          const { text, osc52Blocked } = stripDangerousSequences(batch);
          if (osc52Blocked > 0) this.reportStatus(`已拦截 ${osc52Blocked} 个远端剪贴板请求`);
          // 4) 超长行截断并标记（RT-07-19/20/23）。
          runtime.terminal.write(truncateLongLine(text));
          written = true;
        }
        // 5) 渲染积压超限（内存压力）：丢弃显示缓存并警告，不断连（RT-07-22）。
        if (runtime.throttle.pendingCount() > 64) {
          const dropped = runtime.throttle.dropPendingForMemoryPressure();
          if (dropped > 0) {
            this.reportStatus(`输出过快，已丢弃 ${dropped} 块待显示数据（连接保持）`);
          }
        } else if (!written) {
          // 窗口配额用尽：提示节流中（RT-07-21 警告）。
          this.reportStatus("输出过快，正在节流显示（连接保持，数据继续接收）");
        }
        // 新输出到达时更新查找结果（RT-08-06）。
        runtime?.findBar?.refreshSnapshot();
        break;
      }
      case "authPrompt": {
        const tabId = this.tabIdBySession(event.sessionId);
        if (tabId) this.showAuthPromptDialog(tabId, event);
        break;
      }
      case "hostKeyUnknown":
      case "hostKeyChanged":
        // 由连接错误触发对话框；此事件用于会话级提示（不阻塞）。
        break;
      case "disconnected": {
        const tabId = this.tabIdBySession(event.sessionId);
        if (!tabId) return;
        this.hosts = markDisconnected(
          this.hosts,
          tabId,
          event.reason,
          event.message,
        );
        this.renderHostTabs();
        this.renderStatusBar();
        break;
      }
    }
  }

  private tabIdBySession(sessionId: string): string | null {
    for (const host of this.hosts) {
      for (const tab of host.terminals) {
        if (tab.sessionId === sessionId) return tab.id;
      }
    }
    return null;
  }

  // ---------------------------------------------------------------- 渲染

  private renderShell(): void {
    this.root.innerHTML = `
      <section class="terminal-page" aria-label="终端">
        <div id="host-tabs" class="host-tabs" role="tablist" aria-label="主机标签"></div>
        <div id="terminal-area" class="terminal-area"></div>
        <div id="terminal-status" class="terminal-status" role="status" aria-live="polite"></div>
        <dialog id="terminal-dialog" class="terminal-dialog"></dialog>
      </section>`;
  }

  private renderHostTabs(): void {
    const bar = this.root.querySelector<HTMLElement>("#host-tabs");
    if (!bar) return;
    bar.innerHTML = this.hosts
      .map(
        (host) => `
        <div class="host-tab" data-host-id="${host.id}">
          <span class="host-tab-name">${escapeHtml(host.name)}</span>
          <span class="host-tab-terminals" role="tablist" aria-label="终端子标签">
            ${host.terminals
              .map(
                (tab) => `
              <span class="terminal-tab ${tab.id === this.activeTabId ? "active" : ""}"
                    role="tab" aria-selected="${tab.id === this.activeTabId}"
                    data-tab-id="${tab.id}" draggable="true"
                    title="${escapeAttr(tab.title)}">
                <span class="terminal-tab-title">${escapeHtml(tab.title)}</span>
                <span class="terminal-tab-status">${statusGlyph(tab.status)}</span>
                <button type="button" class="terminal-tab-close"
                        aria-label="关闭终端 ${escapeAttr(tab.title)}">×</button>
              </span>`,
              )
              .join("")}
          </span>
          <button type="button" class="host-tab-close" aria-label="关闭主机标签 ${escapeAttr(host.name)}">×</button>
        </div>`,
      )
      .join("");

    bar.querySelectorAll<HTMLElement>(".terminal-tab").forEach((element) => {
      const tabId = element.dataset.tabId ?? "";
      element.addEventListener("click", (click) => {
        if ((click.target as HTMLElement).closest(".terminal-tab-close")) return;
        this.activeTabId = tabId;
        this.renderHostTabs();
        this.renderActiveTerminal();
      });
      element.addEventListener("dragstart", (drag) => {
        drag.dataTransfer?.setData("text/tab-id", tabId);
      });
      element.addEventListener("dragover", (drag) => drag.preventDefault());
      element.addEventListener("drop", (drop) => {
        drop.preventDefault();
        const draggedId = drop.dataTransfer?.getData("text/tab-id");
        if (!draggedId || draggedId === tabId) return;
        const found = findTab(this.hosts, draggedId);
        const target = findTab(this.hosts, tabId);
        if (!found || !target || found.host.id !== target.host.id) return; // 跨主机忽略
        const fromIndex = found.host.terminals.findIndex((t) => t.id === draggedId);
        const toIndex = target.host.terminals.findIndex((t) => t.id === tabId);
        this.hosts = reorderTerminalTabs(this.hosts, found.host.id, fromIndex, toIndex);
        this.renderHostTabs();
      });
    });
    bar.querySelectorAll<HTMLButtonElement>(".terminal-tab-close").forEach((button) => {
      button.addEventListener("click", () => {
        const tabId = button.closest<HTMLElement>(".terminal-tab")?.dataset.tabId ?? "";
        this.requestCloseTerminal(tabId);
      });
    });
    bar.querySelectorAll<HTMLButtonElement>(".host-tab-close").forEach((button) => {
      button.addEventListener("click", () => {
        const hostId = button.closest<HTMLElement>(".host-tab")?.dataset.hostId ?? "";
        this.requestCloseHost(hostId);
      });
    });
  }

  private renderActiveTerminal(): void {
    const area = this.root.querySelector<HTMLElement>("#terminal-area");
    if (!area) return;
    const found = this.activeTabId ? findTab(this.hosts, this.activeTabId) : null;
    if (!found) {
      area.innerHTML = `<p class="terminal-empty">没有打开的终端。从主机列表点击"连接"开始。</p>`;
      this.renderStatusBar();
      return;
    }
    const { tab } = found;
    let runtime = this.runtimes.get(tab.id);
    if (!runtime) {
      const container = document.createElement("div");
      container.className = "xterm-container";
      container.dataset.tabId = tab.id;
      area.innerHTML = "";
      area.append(container);
      // 禁止 ligatures：xterm 6 的 DOM 渲染由字体栈决定，系统等宽字体栈
      // （ui-monospace 等）本身不启用合字；不注册任何 character joiner
      // （PRD §7.2：禁止 ligatures）。不注册 link provider，远端超链接
      // 不自动打开（RT-07-13 在终端侧的最小实现）。
      const terminal = new Terminal({
        scrollback: 10000,
        fontFamily:
          'ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace',
        cursorBlink: true,
      });
      const fit = new FitAddon();
      terminal.loadAddon(fit);
      terminal.open(container);
      // 每个子标签的查找栏挂在自己的容器内（RT-08-17：DOM 级会话隔离）。
      const findHost = document.createElement("div");
      findHost.className = "find-host";
      container.append(findHost);
      const findBar = new FindBarController(terminal, findHost, (message) =>
        this.reportStatus(message),
      );
      runtime = { terminal, fit, container, cols: 80, rows: 24, findBar, throttle: new OutputThrottle() };
      this.runtimes.set(tab.id, runtime);
      this.wireTerminal(tab, runtime);
      this.observeResize(tab.id, runtime);
    } else {
      area.innerHTML = "";
      area.append(runtime.container);
    }
    runtime.terminal.focus();
    this.fitTerminal(tab.id);
    this.renderStatusBar();
  }

  private wireTerminal(tab: TerminalTab, runtime: TerminalRuntime): void {
    const { terminal } = runtime;
    terminal.onData((data) => {
      if (tab.status !== "connected" || !tab.sessionId) {
        this.reportError(
          tab.status === "disconnected"
            ? "会话已断开，请新建终端连接"
            : "尚未连接，无法发送输入",
        );
        return;
      }
      sshSendInput(tab.sessionId, data).catch((value) => {
        const error = normalizeError(value);
        this.reportError(describeInputError(error));
      });
    });
    terminal.onTitleChange((title) => {
      this.hosts = setTabTitle(this.hosts, tab.id, title);
      this.renderHostTabs();
    });
    terminal.attachCustomKeyEventHandler((event) => {
      const meta = event.metaKey || event.ctrlKey;
      // ⌘F / Ctrl+F 打开查找栏（RT-08-08）；仅在有查找栏时消费。
      if (runtime.findBar?.handleTerminalKey(event)) return false;
      if (event.type === "keydown" && meta && event.key.toLowerCase() === "v") {
        void this.handlePaste(tab, runtime);
        return false; // 阻止 xterm 默认处理，走确认流程
      }
      if (event.type === "keydown" && meta && event.key.toLowerCase() === "c") {
        // 复制策略（RT-09-01/02/03）：只复制明确选中的文本；原样保留空白与换行；
        // 大选择先确认；无选择时不复制全屏，交给 xterm 处理（发送 ^C）。
        const decision = classifyCopy(terminal.getSelection());
        if (decision.kind === "none") {
          // 存在选区但读取为空（典型：仅含空白，被上游 xterm 裁剪）：
          // 提示未复制并消费按键，避免把复制意图误当作"无选择"而发送 ^C。
          if (terminal.hasSelection()) {
            this.reportStatus("所选内容为空或仅含空白，未复制");
            return false;
          }
          return true;
        }
        if (decision.kind === "confirm") {
          const confirmed = window.confirm(copyConfirmMessage(decision.chars, decision.lines));
          if (!confirmed) {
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

  private observeResize(tabId: string, runtime: TerminalRuntime): void {
    const observer = new ResizeObserver(() => this.fitTerminal(tabId));
    observer.observe(runtime.container.parentElement ?? runtime.container);
    runtime.resizeObserver = observer;
  }

  private fitTerminal(tabId: string): void {
    const runtime = this.runtimes.get(tabId);
    const found = findTab(this.hosts, tabId);
    if (!runtime || !found) return;
    try {
      runtime.fit.fit();
      const { cols, rows } = runtime.terminal;
      if (cols === runtime.cols && rows === runtime.rows) return;
      runtime.cols = cols;
      runtime.rows = rows;
      if (found.tab.status === "connected" && found.tab.sessionId) {
        sshResize(found.tab.sessionId, cols, rows).catch((value) => {
          const error = normalizeError(value);
          this.reportError(describeInputError(error));
        });
      }
    } catch {
      // 容器尚未布局完成时 fit 可能抛错；忽略，等下一次 ResizeObserver。
    }
  }

  private renderStatusBar(): void {
    const bar = this.root.querySelector<HTMLElement>("#terminal-status");
    if (!bar) return;
    const found = this.activeTabId ? findTab(this.hosts, this.activeTabId) : null;
    if (!found) {
      bar.textContent = "";
      return;
    }
    const { tab } = found;
    if (tab.status === "disconnected") {
      // 内容保留可见；明确显示原因，不自动重连（RT-06-07 / RT-06-07 内容保留）。
      // 错误状态提供“查看本地错误日志”入口（RT-11-20）；正常状态不显示。
      this.renderErrorStatus(
        bar,
        `已断开（${tab.reason || "unknown"}）：${tab.message || "连接已结束"}`,
      );
      return;
    }
    if (tab.status === "failed") {
      this.renderErrorStatus(bar, "连接失败");
      return;
    }
    bar.textContent =
      tab.status === "connected"
        ? "已连接"
        : tab.status === "authenticating"
          ? "正在认证…"
          : "正在连接…";
  }

  private reportStatus(message: string): void {
    const bar = this.root.querySelector<HTMLElement>("#terminal-status");
    if (bar) bar.textContent = message;
  }

  /** 错误状态：错误文案 + 仅错误时出现的“查看本地错误日志”入口（RT-11-20）。 */
  private reportError(message: string): void {
    const bar = this.root.querySelector<HTMLElement>("#terminal-status");
    if (bar) this.renderErrorStatus(bar, message);
  }

  private renderErrorStatus(bar: HTMLElement, message: string): void {
    const text = document.createElement("span");
    text.className = "terminal-status-error";
    text.textContent = message;
    bar.replaceChildren(text, createLogLinkButton());
  }

  // ---------------------------------------------------------------- 对话框

  private dialog(): HTMLDialogElement {
    const element = this.root.querySelector<HTMLDialogElement>("#terminal-dialog");
    if (!element) throw new Error("missing terminal dialog");
    return element;
  }

  private showConnectDialog(host: HostView): void {
    this.pendingAuth = null;
    const dialog = this.dialog();
    dialog.innerHTML = `
      <form method="dialog" id="connect-form" class="connect-form">
        <h3>连接 ${escapeHtml(host.name)}（${escapeHtml(host.address)}:${host.port}）</h3>
        <label>认证方式
          <select id="auth-method">
            <option value="password">密码</option>
            <option value="key_reference">私钥文件</option>
            <option value="agent">SSH Agent</option>
            <option value="keyboard_interactive">交互式 / MFA</option>
          </select>
        </label>
        <div id="auth-fields">
          <label>密码 <input id="auth-password" type="password" autocomplete="off" /></label>
        </div>
        <p id="connect-error" class="connect-error" role="alert"></p>
        <menu>
          <button id="connect-cancel" type="button" value="cancel">取消</button>
          <button id="connect-submit" type="submit" value="connect">连接</button>
        </menu>
      </form>`;
    const method = dialog.querySelector<HTMLSelectElement>("#auth-method")!;
    const fields = dialog.querySelector<HTMLElement>("#auth-fields")!;
    method.addEventListener("change", () => {
      fields.innerHTML = authFieldsHtml(method.value);
    });
    dialog
      .querySelector<HTMLButtonElement>("#connect-cancel")!
      .addEventListener("click", () => {
        dialog.close();
        this.onConnectCancelled();
      });
    dialog
      .querySelector<HTMLFormElement>("#connect-form")!
      .addEventListener("submit", (submit) => {
        submit.preventDefault();
        const auth = readAuthForm(dialog);
        if (!auth) return;
        void this.startConnect(host, auth);
      });
    dialog.showModal();
  }

  private async startConnect(host: HostView, auth: ConnectAuth): Promise<void> {
    const dialog = this.dialog();
    const found = this.hosts
      .find((entry) => entry.id === host.id)
      ?.terminals.find((tab) => tab.sessionId === null && tab.status !== "failed");
    const tabId = found?.id ?? this.activeTabId;
    if (!tabId) return;
    const runtime = this.runtimes.get(tabId);
    const cols = runtime?.cols ?? 80;
    const rows = runtime?.rows ?? 24;
    dialog
      .querySelector<HTMLElement>("#connect-error")!
      .replaceChildren("连接中…");
    try {
      const sessionId = await sshConnect({
        hostId: host.id,
        auth,
        cols,
        rows,
        // xterm.js 6.0 内置 256 色调色板（extendedAnsi，16-255，见
        // xterm.d.ts ITheme），因此 capabilities.colors_256 恒为 true，
        // 后端据此发送 TERM=xterm-256color（RT-07-08：能力匹配）。
        colors256: TERMINAL_SUPPORTS_256_COLOR,
      });
      this.hosts = setTabStatus(this.hosts, tabId, "connected", sessionId);
      // 连接成功即清除暂存的认证材料（密码/passphrase 不驻留内存）。
      this.pendingAuth = null;
      dialog.close();
      this.renderHostTabs();
      this.renderStatusBar();
    } catch (value) {
      const error = normalizeError(value);
      if (error.code === "host_key_unknown" && error.hostKey) {
        // 记住本次认证参数用于指纹确认后的重试；确认流程结束后立即
        // 清除（密码/passphrase 不长期驻留内存）。
        const found = this.hosts
          .find((entry) => entry.id === host.id)
          ?.terminals.find((tab) => tab.status !== "failed" && tab.sessionId === null);
        if (found) this.pendingAuth = { tabId: found.id, host, auth };
        this.showHostKeyUnknownDialog(host, error);
        return;
      }
      if (error.code === "host_key_changed" && error.hostKey) {
        this.showHostKeyChangedDialog(host, error);
        return;
      }
      const element = dialog.querySelector<HTMLElement>("#connect-error")!;
      // 连接/认证失败时在错误提示处提供“查看本地错误日志”入口（RT-11-20）。
      const message = document.createElement("span");
      message.textContent = describeConnectError(error);
      element.replaceChildren(message, createLogLinkButton());
      // 保留对话框供用户手动重试（不自动重试）。
    }
  }

  private showHostKeyUnknownDialog(host: HostView, error: ReturnType<typeof normalizeError>): void {
    const details = error.hostKey!;
    const dialog = this.dialog();
    dialog.innerHTML = `
      <div class="hostkey-dialog">
        <h3>首次连接：确认主机指纹</h3>
        <p>无法验证 ${escapeHtml(details.address)}:${details.port} 的主机身份。</p>
        <p>密钥类型：<code>${escapeHtml(details.algorithm ?? "")}</code></p>
        <p>SHA-256 指纹：<code class="fingerprint">${escapeHtml(details.fingerprint ?? "")}</code></p>
        <p class="hostkey-warn">请通过可信渠道核对该指纹后再信任。</p>
        <menu>
          <button id="hostkey-cancel" type="button">取消</button>
          <button id="hostkey-trust" type="button">信任并连接</button>
        </menu>
      </div>`;
    dialog
      .querySelector<HTMLButtonElement>("#hostkey-cancel")!
      .addEventListener("click", () => {
        dialog.close();
        this.onConnectCancelled();
      });
    dialog
      .querySelector<HTMLButtonElement>("#hostkey-trust")!
      .addEventListener("click", () => {
        void hostKeyTrust({
          address: details.address,
          port: details.port,
          algorithm: details.algorithm ?? "",
          fingerprint: details.fingerprint ?? "",
        })
          .then(() => {
            // 指纹已固定：用原认证参数重试连接。
            const pending = this.pendingAuth;
            // 认证材料仅此一次重试使用，取走即清。
            this.pendingAuth = null;
            if (pending) {
              void this.startConnect(host, pending.auth);
            } else {
              dialog.close();
              this.showConnectDialog(host);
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
    dialog.showModal();
  }

  private showHostKeyChangedDialog(host: HostView, error: ReturnType<typeof normalizeError>): void {
    const details = error.hostKey!;
    const dialog = this.dialog();
    dialog.innerHTML = `
      <div class="hostkey-dialog">
        <h3>警告：主机密钥已变更</h3>
        <p>${escapeHtml(details.address)}:${details.port} 的主机密钥与已保存的不一致，连接已阻断。</p>
        <p>已保存：<code>${escapeHtml(details.storedAlgorithm ?? "")}</code>
           <code class="fingerprint">${escapeHtml(details.storedFingerprint ?? "")}</code></p>
        <p>本次呈现：<code>${escapeHtml(details.algorithm ?? "")}</code>
           <code class="fingerprint">${escapeHtml(details.fingerprint ?? "")}</code></p>
        <p class="hostkey-warn">如果确认服务器合法更换了密钥，可忘记旧密钥后重新确认；否则请勿继续（可能是中间人攻击）。</p>
        <menu>
          <button id="hostkey-cancel" type="button">取消</button>
          <button id="hostkey-forget" type="button">忘记旧密钥并重新确认</button>
        </menu>
      </div>`;
    dialog
      .querySelector<HTMLButtonElement>("#hostkey-cancel")!
      .addEventListener("click", () => {
        dialog.close();
        this.onConnectCancelled();
      });
    dialog
      .querySelector<HTMLButtonElement>("#hostkey-forget")!
      .addEventListener("click", () => {
        void hostKeyForget(details.address, details.port)
          .then(() => {
            dialog.close();
            // 忘记后重新连接会走 unknown 确认流程（绝不自动信任新密钥）。
            this.showConnectDialog(host);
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
    dialog.showModal();
  }

  private showAuthPromptDialog(tabId: string, event: Extract<SshEvent, { type: "authPrompt" }>): void {
    const dialog = this.dialog();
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
          <button type="submit" value="submit">提交</button>
        </menu>
      </form>`;
    dialog
      .querySelector<HTMLButtonElement>("#prompt-cancel")!
      .addEventListener("click", () => {
        dialog.close();
        void sshAuthRespond(event.sessionId, []).catch(() => {});
        this.reportStatus("已取消认证提示");
      });
    dialog
      .querySelector<HTMLFormElement>("#prompt-form")!
      .addEventListener("submit", (submit) => {
        submit.preventDefault();
        const responses = event.prompts.map(
          (_prompt, index) =>
            dialog.querySelector<HTMLInputElement>(`[name="response-${index}"]`)!.value,
        );
        void sshAuthRespond(event.sessionId, responses)
          .then(() => dialog.close())
          .catch((value) => {
            const error = normalizeError(value);
            this.reportError(describeInputError(error));
          });
      });
    dialog.showModal();
    void tabId;
  }

  // ---------------------------------------------------------------- 关闭

  private requestCloseTerminal(tabId: string): void {
    const result = closeTerminalTab(this.hosts, tabId, false);
    if (result !== null) {
      // 未连接的标签直接关闭，无需确认。
      this.hosts = result;
      if (this.activeTabId === tabId) this.activeTabId = null;
      this.disposeRuntime(tabId);
      this.renderHostTabs();
      this.renderActiveTerminal();
      return;
    }
    const confirmed = window.confirm("关闭该终端？连接将结束且不会自动重连。");
    if (!confirmed) return;
    const found = findTab(this.hosts, tabId);
    if (found?.tab.sessionId && found.tab.status !== "disconnected") {
      void sshDisconnect(found.tab.sessionId).catch(() => {});
    }
    this.hosts = closeTerminalTab(this.hosts, tabId, true)!;
    if (this.activeTabId === tabId) this.activeTabId = null;
    this.disposeRuntime(tabId);
    this.renderHostTabs();
    this.renderActiveTerminal();
    if (this.hosts.length === 0) {
      // 关闭最后一个主机标签回到主机列表，应用不退出（RT-07-03）。
      this.onExit();
    }
  }

  private requestCloseHost(hostId: string): void {
    const result = closeHostTab(this.hosts, hostId, false);
    if (result !== null) {
      this.hosts = result;
      this.activeTabId = null;
      this.renderHostTabs();
      this.renderActiveTerminal();
      return;
    }
    const confirmed = window.confirm("关闭该主机的全部终端？连接将结束且不会自动重连。");
    if (!confirmed) return;
    const host = this.hosts.find((entry) => entry.id === hostId);
    for (const tab of host?.terminals ?? []) {
      if (tab.sessionId && tab.status !== "disconnected") {
        void sshDisconnect(tab.sessionId).catch(() => {});
      }
      this.disposeRuntime(tab.id);
    }
    this.hosts = closeHostTab(this.hosts, hostId, true)!;
    this.activeTabId = null;
    this.renderHostTabs();
    this.renderActiveTerminal();
    if (this.hosts.length === 0) this.onExit();
  }

  private onConnectCancelled(): void {
    // 用户取消连接：移除尚未连上的临时子标签。
    for (const host of this.hosts) {
      for (const tab of [...host.terminals]) {
        if (tab.sessionId === null && tab.status !== "failed") {
          this.hosts = closeTerminalTab(this.hosts, tab.id, true)!;
          this.disposeRuntime(tab.id);
          if (this.activeTabId === tab.id) this.activeTabId = null;
        }
      }
    }
    this.renderHostTabs();
    this.renderActiveTerminal();
    if (this.hosts.length === 0) this.onExit();
  }

  private handlePaste(tab: TerminalTab, runtime: TerminalRuntime): void {
    void navigator.clipboard
      .readText()
      .then((text) => {
        const decision = classifyPaste(text);
        const doPaste = () => runtime.terminal.paste(text);
        if (decision.kind === "paste") {
          doPaste();
          return;
        }
        const confirmed = window.confirm(
          pasteConfirmMessage(decision.lines, decision.chars),
        );
        if (confirmed) doPaste();
        else this.reportStatus("已取消粘贴");
      })
      .catch(() => this.reportError("无法读取剪贴板（浏览器权限或系统限制）"));
  }

  private disposeRuntime(tabId: string): void {
    const runtime = this.runtimes.get(tabId);
    if (!runtime) return;
    runtime.resizeObserver?.disconnect();
    runtime.resizeObserver = undefined;
    runtime.findBar?.dispose();
    runtime.terminal.dispose();
    runtime.container.remove();
    this.runtimes.delete(tabId);
  }
}

function statusGlyph(status: TerminalTab["status"]): string {
  switch (status) {
    case "connected":
      return "●";
    case "connecting":
    case "authenticating":
      return "◐";
    case "failed":
      return "✕";
    case "disconnected":
      return "○";
  }
}

function authFieldsHtml(method: string): string {
  switch (method) {
    case "password":
      return `<label>密码 <input id="auth-password" type="password" autocomplete="off" /></label>`;
    case "key_reference":
      return `
        <label>私钥路径 <input id="auth-key-path" type="text" autocomplete="off"
               placeholder="/Users/you/.ssh/id_ed25519" /></label>
        <label>解锁口令（可选） <input id="auth-passphrase" type="password" autocomplete="off" /></label>`;
    case "agent":
      return `<p class="auth-hint">将使用本机 SSH Agent（SSH_AUTH_SOCK / Pageant）。</p>`;
    case "keyboard_interactive":
      return `<p class="auth-hint">服务器将发送交互式提示（如 MFA 验证码），逐条回答。</p>`;
    default:
      return "";
  }
}

function readAuthForm(dialog: HTMLDialogElement): ConnectAuth | null {
  const method = dialog.querySelector<HTMLSelectElement>("#auth-method")!.value;
  switch (method) {
    case "password": {
      const password =
        dialog.querySelector<HTMLInputElement>("#auth-password")?.value ?? "";
      if (!password) return null;
      return { method: "password", password };
    }
    case "key_reference": {
      const keyPath =
        dialog.querySelector<HTMLInputElement>("#auth-key-path")?.value ?? "";
      if (!keyPath) return null;
      const passphrase =
        dialog.querySelector<HTMLInputElement>("#auth-passphrase")?.value || undefined;
      return { method: "key_reference", keyPath, passphrase };
    }
    case "agent":
      return { method: "agent" };
    case "keyboard_interactive":
      return { method: "keyboard_interactive" };
    default:
      return null;
  }
}

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[char] ?? char,
  );
}

function escapeAttr(value: string): string {
  return escapeHtml(value);
}

/**
 * “查看本地错误日志”按钮（RT-11-20）：仅由错误状态渲染函数创建，
 * 正常状态不会出现在 DOM 中；不提供通用日志面板。
 */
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
