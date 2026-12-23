//! SFTP 页面（阶段 7-8 UI）：目录列表/路径栏/导航/操作/隐藏文件切换。
//!
//! - 只读当前目录，手动刷新，不轮询不递归（RT-10-01）；
//! - stale 列表禁写：列表 stale 时只允许刷新（RT-10-04）；
//! - 删除/重命名/创建目录操作前明确确认；
//! - 名称列优先；长名称不静默截断（CSS 处理，RT-10-10）。
//! - 错误状态提供“查看本地错误日志”入口（仅错误时显示，RT-11-20）；
//!   正常状态不显示，不提供通用日志面板。

import type { HostView } from "../../services/tauri_api/hosts";
import { openLogViewer } from "../recovery/logViewer";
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
  type SftpEntry,
  type SftpProgressEvent,
  type SftpTask,
} from "../../services/tauri_api/sftp";

export class SftpPage {
  private sessionId: string | null = null;
  private currentPath = "";
  private entries: SftpEntry[] = [];
  private showHidden = false;
  private stale = false;
  private busy = false;
  private unlisten: (() => void) | null = null;
  private tasks: SftpTask[] = [];
  private readonly root: HTMLElement;
  private readonly host: HostView;
  private readonly onExit: () => void;

  constructor(root: HTMLElement, host: HostView, onExit: () => void) {
    this.root = root;
    this.host = host;
    this.onExit = onExit;
  }

  async init(password: string): Promise<void> {
    this.renderShell();
    this.unlisten = await listenSftpEvents((event) => this.handleTransferEvent(event));
    try {
      this.sessionId = await sftpConnect(this.host.id, password);
      await this.refresh();
      await this.loadTasks();
    } catch (value) {
      const error = value as { code: string; message: string };
      this.reportError(`SFTP 连接失败（${error.code}）：${error.message}`);
    }
  }

  private renderShell(): void {
    this.root.innerHTML = `
      <section class="sftp-page" aria-label="SFTP 文件管理 - ${escapeAttr(this.host.name)}">
        <div class="sftp-toolbar" role="toolbar" aria-label="SFTP 工具">
          <button id="sftp-back" type="button" aria-label="返回主机列表">← 返回</button>
          <span class="sftp-path" aria-label="当前路径">…</span>
          <button id="sftp-refresh" type="button" aria-label="刷新目录">刷新</button>
          <button id="sftp-up" type="button" aria-label="上级目录">↑ 上级</button>
          <label><input id="sftp-hidden" type="checkbox" aria-label="显示隐藏文件" /> 隐藏文件</label>
          <button id="sftp-mkdir" type="button" aria-label="创建目录">+ 目录</button>
          <button id="sftp-upload" type="button" aria-label="上传文件">↑ 上传</button>
          <button id="sftp-download" type="button" aria-label="下载文件">↓ 下载</button>
        </div>
        <div class="sftp-tasks" aria-label="传输任务">
          <div id="sftp-task-list" role="list"></div>
        </div>
        <table class="sftp-table">
          <thead><tr>
            <th scope="col">名称</th><th scope="col">类型</th><th scope="col">大小</th>
            <th scope="col">修改时间</th><th scope="col">权限（只读）</th><th scope="col">操作</th>
          </tr></thead>
          <tbody id="sftp-rows"></tbody>
        </table>
        <div id="sftp-status" class="terminal-status" role="status" aria-live="polite"></div>
        <dialog id="sftp-dialog" class="terminal-dialog"></dialog>
      </section>`;
    this.root.querySelector("#sftp-back")!.addEventListener("click", () => {
      this.onExit();
    });
    this.root.querySelector("#sftp-refresh")!.addEventListener("click", () => {
      void this.refresh();
    });
    this.root.querySelector("#sftp-up")!.addEventListener("click", () => {
      void this.enter("..");
    });
    this.root.querySelector("#sftp-hidden")!.addEventListener("change", (event) => {
      this.showHidden = (event.target as HTMLInputElement).checked;
      void this.refresh();
    });
    this.root.querySelector("#sftp-mkdir")!.addEventListener("click", () => {
      this.showMkdirDialog();
    });
    this.root.querySelector("#sftp-upload")!.addEventListener("click", () => {
      this.requestUpload();
    });
    this.root.querySelector("#sftp-download")!.addEventListener("click", () => {
      this.requestDownload();
    });
  }

  private async refresh(): Promise<void> {
    if (!this.sessionId || this.busy) return;
    this.busy = true;
    try {
      const listing = await sftpListDir(this.sessionId, ".", this.showHidden);
      this.currentPath = listing.currentPath;
      this.entries = listing.entries;
      this.stale = listing.stale;
      this.renderList();
      this.renderPath();
    } catch (value) {
      this.reportError(describe(value));
    } finally {
      this.busy = false;
    }
  }

  private async enter(name: string): Promise<void> {
    if (!this.sessionId || this.busy) return;
    this.busy = true;
    try {
      const listing = await sftpListDir(this.sessionId, name, this.showHidden);
      this.currentPath = listing.currentPath;
      this.entries = listing.entries;
      this.stale = listing.stale;
      this.renderList();
      this.renderPath();
    } catch (value) {
      this.reportError(describe(value));
    } finally {
      this.busy = false;
    }
  }

  private renderPath(): void {
    this.root.querySelector<HTMLElement>(".sftp-path")!.textContent = this.currentPath;
    if (this.stale) {
      this.reportError("列表已过期（stale）：请刷新后再执行写操作");
    }
  }

  private renderList(): void {
    const tbody = this.root.querySelector<HTMLElement>("#sftp-rows");
    if (!tbody) return;
    tbody.innerHTML = this.entries
      .map(
        (entry) => `
        <tr data-name="${escapeAttr(entry.name)}" data-kind="${entry.kind}">
          <td class="sftp-name">${entry.kind === "dir" ? "📁 " : entry.kind === "symlink" ? "🔗 " : ""}${escapeHtml(entry.name)}</td>
          <td>${entry.kind}</td>
          <td>${entry.size === null ? "—" : formatSize(entry.size)}</td>
          <td>${entry.modifiedAt === null ? "—" : new Date(entry.modifiedAt * 1000).toLocaleString()}</td>
          <td><code>${escapeHtml(entry.permissions)}</code></td>
          <td>
            ${entry.kind === "dir" ? `<button type="button" class="sftp-enter" aria-label="进入 ${escapeAttr(entry.name)}">进入</button>` : ""}
            <button type="button" class="sftp-rename" aria-label="重命名 ${escapeAttr(entry.name)}">改名</button>
            <button type="button" class="sftp-delete" aria-label="删除 ${escapeAttr(entry.name)}">删除</button>
          </td>
        </tr>`,
      )
      .join("");
    tbody.querySelectorAll<HTMLButtonElement>(".sftp-enter").forEach((button) => {
      button.addEventListener("click", () => {
        const name = button.closest("tr")?.dataset.name;
        if (name) void this.enter(name);
      });
    });
    tbody.querySelectorAll<HTMLButtonElement>(".sftp-rename").forEach((button) => {
      button.addEventListener("click", () => {
        const name = button.closest("tr")?.dataset.name;
        if (name) this.showRenameDialog(name);
      });
    });
    tbody.querySelectorAll<HTMLButtonElement>(".sftp-delete").forEach((button) => {
      button.addEventListener("click", () => {
        const row = button.closest("tr");
        const name = row?.dataset.name;
        const kind = row?.dataset.kind;
        if (name) this.requestDelete(name, kind === "dir");
      });
    });
  }

  private dialog(): HTMLDialogElement {
    return this.root.querySelector<HTMLDialogElement>("#sftp-dialog")!;
  }

  private showMkdirDialog(): void {
    if (this.stale) {
      this.reportError("列表已过期：请先刷新");
      return;
    }
    const dialog = this.dialog();
    dialog.innerHTML = `
      <form method="dialog" class="sftp-form">
        <h3>创建目录（单级）</h3>
        <label>目录名 <input id="sftp-mkdir-name" type="text" autocomplete="off" /></label>
        <p class="sftp-hint">仅接受单个目录名；不支持多级路径。</p>
        <menu>
          <button type="button" id="sftp-cancel">取消</button>
          <button type="submit" id="sftp-ok">创建</button>
        </menu>
      </form>`;
    dialog.querySelector("#sftp-cancel")!.addEventListener("click", () => dialog.close());
    dialog
      .querySelector("#sftp-ok")!
      .addEventListener("click", (event) => {
        event.preventDefault();
        const name = dialog.querySelector<HTMLInputElement>("#sftp-mkdir-name")!.value.trim();
        if (!name || !this.sessionId) return;
        void sftpMkdir(this.sessionId, name)
          .then(() => {
            dialog.close();
            return this.refresh();
          })
          .catch((value) => this.reportError(describe(value)));
      });
    dialog.showModal();
  }

  private showRenameDialog(oldName: string): void {
    if (this.stale) {
      this.reportError("列表已过期：请先刷新");
      return;
    }
    const dialog = this.dialog();
    dialog.innerHTML = `
      <form method="dialog" class="sftp-form">
        <h3>重命名</h3>
        <p>将 <code>${escapeHtml(oldName)}</code> 重命名为：</p>
        <label>新名称 <input id="sftp-rename-name" type="text" autocomplete="off" value="${escapeAttr(oldName)}" /></label>
        <menu>
          <button type="button" id="sftp-cancel">取消</button>
          <button type="submit" id="sftp-ok">重命名</button>
        </menu>
      </form>`;
    dialog.querySelector("#sftp-cancel")!.addEventListener("click", () => dialog.close());
    dialog
      .querySelector("#sftp-ok")!
      .addEventListener("click", (event) => {
        event.preventDefault();
        const newName = dialog.querySelector<HTMLInputElement>("#sftp-rename-name")!.value.trim();
        if (!newName || newName === oldName || !this.sessionId) return;
        void sftpRename(this.sessionId, oldName, newName)
          .then(() => {
            dialog.close();
            return this.refresh();
          })
          .catch((value) => this.reportError(describe(value)));
      });
    dialog.showModal();
  }

  private requestDelete(name: string, isDir: boolean): void {
    if (this.stale) {
      this.reportError("列表已过期：请先刷新");
      return;
    }
    const confirmed = window.confirm(
      isDir ? `删除空目录 "${name}"？` : `删除文件 "${name}"？此操作不可撤销。`,
    );
    if (!confirmed || !this.sessionId) return;
    void sftpDelete(this.sessionId, name, isDir)
      .then(() => this.refresh())
      .catch((value) => this.reportError(describe(value)));
  }

  /** WebView 无文件选择器（capabilities 为空）：用 prompt 输入本地路径。 */
  private requestUpload(): void {
    if (!this.sessionId || this.stale) {
      this.reportError("列表已过期或未连接：请先刷新");
      return;
    }
    const local = window.prompt("本地文件路径（上传）：");
    if (!local) return;
    const remoteName = window.prompt("远端文件名（留在当前目录）：", local.split("/").pop() ?? "file");
    if (!remoteName) return;
    const remotePath = joinRemote(this.currentPath, remoteName);
    void sftpUpload(this.sessionId, this.host.id, remotePath, local)
      .then(() => this.pump())
      .catch((value) => this.reportError(describe(value)));
  }

  /** 下载：远端文件名 + 本地保存路径。 */
  private requestDownload(): void {
    if (!this.sessionId || this.stale) {
      this.reportError("列表已过期或未连接：请先刷新");
      return;
    }
    const name = window.prompt("要下载的远端文件名（当前目录）：");
    if (!name) return;
    const local = window.prompt("本地保存路径：", `/tmp/${name}`);
    if (!local) return;
    const remotePath = joinRemote(this.currentPath, name);
    void sftpDownload(this.sessionId, this.host.id, remotePath, local)
      .then(() => this.pump())
      .catch((value) => this.reportError(describe(value)));
  }

  /** 驱动队列：反复调用直到无任务，进度由 sftp://event 推送。 */
  private async pump(): Promise<void> {
    try {
      let more = true;
      while (more) {
        more = await sftpPump();
        await this.loadTasks();
      }
    } catch (value) {
      this.reportError(describe(value));
    }
  }

  private async loadTasks(): Promise<void> {
    try {
      this.tasks = await sftpTasks();
      this.renderTasks();
    } catch {
      // 任务列表失败不影响目录操作。
    }
  }

  private handleTransferEvent(event: SftpProgressEvent): void {
    if (event.type === "finished") {
      void this.loadTasks();
      if (event.status === "completed") this.reportStatus("传输完成");
      else if (event.status === "integrity_failed") this.reportError("校验失败：文件未标记为完整");
      else if (event.status === "cancelled") this.reportStatus("传输已取消");
      else if (event.status === "unknown") this.reportError("传输结果未知（未自动重试）");
      else if (event.status === "failed") this.reportError("传输失败（未自动重试）");
      else if (event.status === "interrupted") this.reportError("传输已中断（未完成，不自动续传）");
      return;
    }
    if (typeof event.transferred === "number") {
      const percent = event.percent !== null && event.percent !== undefined ? `${event.percent}%` : "";
      this.reportStatus(`传输中：${formatSize(event.transferred)} ${percent}`);
      void this.loadTasks();
    }
  }

  private renderTasks(): void {
    const host = this.root.querySelector<HTMLElement>("#sftp-task-list");
    if (!host) return;
    host.innerHTML = this.tasks
      .map(
        (task) => `
        <div class="sftp-task" role="listitem" data-task-id="${escapeAttr(task.id)}">
          <span>${task.kind} · ${escapeHtml(task.remotePath)}</span>
          <span>${task.status}</span>
          <span>${task.transferred}${task.total !== null ? ` / ${task.total}` : ""}</span>
          ${task.status === "queued" || task.status === "running"
            ? `<button type="button" class="sftp-task-cancel" aria-label="取消任务">取消</button>`
            : ""}
        </div>`,
      )
      .join("");
    host.querySelectorAll<HTMLButtonElement>(".sftp-task-cancel").forEach((button) => {
      button.addEventListener("click", () => {
        const id = button.closest<HTMLElement>(".sftp-task")?.dataset.taskId;
        if (!id) return;
        void sftpCancelTask(id)
          .then(() => this.loadTasks())
          .catch((value) => this.reportError(describe(value)));
      });
    });
  }

  private reportStatus(message: string): void {
    const bar = this.root.querySelector<HTMLElement>("#sftp-status");
    if (bar) bar.textContent = message;
  }

  private reportError(message: string): void {
    const bar = this.root.querySelector<HTMLElement>("#sftp-status");
    if (bar) {
      // 仅错误状态追加“查看本地错误日志”入口（RT-11-20）；成功/进行中状态不显示。
      const text = document.createElement("span");
      text.className = "terminal-status-error";
      text.textContent = message;
      bar.replaceChildren(text, createLogLinkButton());
    }
  }

  dispose(): void {
    this.unlisten?.();
    this.unlisten = null;
    this.root.innerHTML = "";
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

function describe(value: unknown): string {
  const error = value as { code?: string; message?: string };
  if (typeof error === "object" && error !== null && typeof error.code === "string") {
    return `操作失败（${error.code}）：${error.message}`;
  }
  return `操作失败：${String(value)}`;
}

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) => {
    const table: Record<string, string> = {
      "&": "&amp;",
      "<": "&lt;",
      ">": "&gt;",
      '"': "&quot;",
      "'": "&#39;",
    };
    return table[char] ?? char;
  });
}

function escapeAttr(value: string): string {
  return escapeHtml(value);
}

/** POSIX 路径拼接（当前目录 + 名称），只读展示用。 */
function joinRemote(base: string, name: string): string {
  if (name.startsWith("/")) return name;
  return `${base.replace(/\/$/, "")}/${name}`;
}

/** “查看本地错误日志”按钮（RT-11-20）：仅由错误状态渲染函数创建。 */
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
