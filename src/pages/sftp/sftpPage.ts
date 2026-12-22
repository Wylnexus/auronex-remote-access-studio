//! SFTP 页面（阶段 7-8 UI）：目录列表/路径栏/导航/操作/隐藏文件切换。
//!
//! - 只读当前目录，手动刷新，不轮询不递归（RT-10-01）；
//! - stale 列表禁写：列表 stale 时只允许刷新（RT-10-04）；
//! - 删除/重命名/创建目录操作前明确确认；
//! - 名称列优先；长名称不静默截断（CSS 处理，RT-10-10）。

import type { HostView } from "../../services/tauri_api/hosts";
import {
  sftpConnect,
  sftpDelete,
  sftpListDir,
  sftpMkdir,
  sftpRename,
  type SftpEntry,
} from "../../services/tauri_api/sftp";

export class SftpPage {
  private sessionId: string | null = null;
  private currentPath = "";
  private entries: SftpEntry[] = [];
  private showHidden = false;
  private stale = false;
  private busy = false;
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
    try {
      this.sessionId = await sftpConnect(this.host.id, password);
      await this.refresh();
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

  private reportError(message: string): void {
    const bar = this.root.querySelector<HTMLElement>("#sftp-status");
    if (bar) {
      bar.innerHTML = `<span class="terminal-status-error">${escapeHtml(message)}</span>`;
    }
  }

  dispose(): void {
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
