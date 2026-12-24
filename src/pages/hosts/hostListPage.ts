//! Host list page (PRD §5): create/edit/duplicate/delete hosts, search, sort,
//! favorite, multi-select with a confirmed batch preview. Rendering happens
//! here; all data comes from the typed IPC wrapper and all domain rules live
//! in Rust (hostForm.ts only holds pure form validation/formatting).

import {
  batchHosts,
  createHost,
  deleteHosts,
  duplicateHost,
  listHosts,
  searchHosts,
  setHostFavorite,
  updateHost,
  type HostView,
  type SortField,
} from "../../services/tauri_api/hosts";
import {
  DEFAULT_FILTERS,
  formatLastConnected,
  reconcileSelection,
  selectionTargets,
  withFilters,
  type HostListFilters,
} from "../../stores/hostList";
import {
  buildHostInput,
  defaultDuplicateName,
  describeHostSaveError,
  makeHostId,
  validateDuplicateName,
  valuesFromHost,
  type HostFormValues,
} from "../../stores/hostForm";

const SORT_FIELDS: Array<{ value: SortField; label: string }> = [
  { value: "name", label: "名称" },
  { value: "address", label: "地址" },
  { value: "port", label: "端口" },
  { value: "username", label: "用户名" },
  { value: "last_connected", label: "最近连接" },
  { value: "favorite", label: "收藏" },
];

/** 主机列表页对外回调：连接主机、数据刷新通知。 */
export interface HostListCallbacks {
  onConnect?: (host: HostView) => void;
  onSftp?: (host: HostView) => void;
  onHostsChanged?: (hosts: HostView[]) => void;
}

export class HostListPage {
  private filters: HostListFilters = { ...DEFAULT_FILTERS };
  private selected = new Set<string>();
  private hosts: HostView[] = [];
  private readonly root: HTMLElement;
  private readonly callbacks: HostListCallbacks;

  constructor(root: HTMLElement, callbacks: HostListCallbacks = {}) {
    this.root = root;
    this.callbacks = callbacks;
  }

  async init(): Promise<void> {
    this.renderShell();
    await this.refresh();
  }

  /** Re-queries the backend with the current filters. */
  async refresh(): Promise<void> {
      try {
        this.hosts = await searchHosts({
        text: this.filters.text,
        favoriteOnly: this.filters.favoriteOnly,
        sortField: this.filters.sortField,
        descending: this.filters.descending,
      });
    } catch {
      this.hosts = await listHosts().catch(() => []);
    }
    this.callbacks.onHostsChanged?.(this.hosts);
    this.reconcileAndRender();
  }

  private reconcileAndRender(): void {
    this.selected = reconcileSelection(
      this.selected,
      new Set(this.hosts.map((host) => host.id)),
    );
    this.renderList();
    this.renderSelectionBar();
  }

  private renderShell(): void {
    this.root.innerHTML = `
      <section class="hosts-page" aria-labelledby="hosts-heading">
        <h2 id="hosts-heading">主机</h2>
        <div class="hosts-toolbar" role="group" aria-label="主机列表工具">
          <button id="host-new" type="button" class="button">+ 新建主机</button>
          <label>搜索 <input id="host-search" type="search" aria-label="搜索主机" placeholder="名称/IP/用户名/标签/端口" /></label>
          <label>排序 <select id="host-sort" aria-label="排序字段">
            ${SORT_FIELDS.map((field) => `<option value="${field.value}">${field.label}</option>`).join("")}
          </select></label>
          <button id="host-desc" type="button" aria-pressed="false">降序</button>
          <label><input id="host-fav-only" type="checkbox" aria-label="仅显示收藏" /> 仅收藏</label>
        </div>
        <table class="hosts-table">
          <thead><tr>
            <th scope="col"><input id="host-select-all" type="checkbox" aria-label="选择当前页全部主机" /></th>
            <th scope="col">名称</th><th scope="col">地址</th><th scope="col">端口</th>
            <th scope="col">用户名</th><th scope="col">最近连接</th><th scope="col">收藏</th>
          </tr></thead>
          <tbody id="host-rows"></tbody>
        </table>
        <div id="host-selection-bar" class="selection-bar" aria-live="polite"></div>
        <p id="host-status" class="help-status" role="status" aria-live="polite"></p>
        <dialog id="host-form-dialog" class="terminal-dialog host-form-dialog" aria-label="主机表单"></dialog>
      </section>`;

    const search = this.q<HTMLInputElement>("#host-search");
    search.addEventListener("input", () => {
      this.filters = withFilters(this.filters, { text: search.value });
      void this.refresh();
    });
    const sort = this.q<HTMLSelectElement>("#host-sort");
    sort.addEventListener("change", () => {
      this.filters = withFilters(this.filters, {
        sortField: sort.value as SortField,
      });
      void this.refresh();
    });
    const desc = this.q<HTMLButtonElement>("#host-desc");
    desc.addEventListener("click", () => {
      const descending = !this.filters.descending;
      this.filters = withFilters(this.filters, { descending });
      desc.setAttribute("aria-pressed", String(descending));
      void this.refresh();
    });
    const favOnly = this.q<HTMLInputElement>("#host-fav-only");
    favOnly.addEventListener("change", () => {
      this.filters = withFilters(this.filters, { favoriteOnly: favOnly.checked });
      void this.refresh();
    });
    const selectAll = this.q<HTMLInputElement>("#host-select-all");
    selectAll.addEventListener("change", () => {
      // Selection is explicit: toggling selects exactly the visible rows.
      this.selected = selectAll.checked
        ? new Set(this.hosts.map((host) => host.id))
        : new Set();
      this.renderList();
      this.renderSelectionBar();
    });
    this.q<HTMLButtonElement>("#host-new").addEventListener("click", () => {
      this.openHostForm(null);
    });
  }

  private renderList(): void {
    const tbody = this.q<HTMLTableSectionElement>("#host-rows");
    tbody.innerHTML = this.hosts
      .map(
        (host) => `
        <tr data-host-id="${escapeAttr(host.id)}">
          <td><input type="checkbox" class="row-select" aria-label="选择 ${escapeAttr(host.name)}"
               ${this.selected.has(host.id) ? "checked" : ""} /></td>
          <td>${escapeHtml(host.name)}</td>
          <td>${escapeHtml(host.address)}</td>
          <td>${host.port}</td>
          <td>${escapeHtml(host.username)}</td>
          <td>${formatLastConnected(host.lastConnectedAt)}</td>
          <td>
            <button type="button" class="host-connect" aria-label="连接 ${escapeAttr(host.name)}">连接</button>
            <button type="button" class="host-sftp" aria-label="SFTP ${escapeAttr(host.name)}">SFTP</button>
            <button type="button" class="host-edit" aria-label="编辑 ${escapeAttr(host.name)}">编辑</button>
            <button type="button" class="host-duplicate" aria-label="复制 ${escapeAttr(host.name)}">复制</button>
            <button type="button" class="host-delete" aria-label="删除 ${escapeAttr(host.name)}">删除</button>
          </td>
          <td><button type="button" class="fav-toggle" aria-label="收藏 ${escapeAttr(host.name)}"
               aria-pressed="${host.favorite}">${host.favorite ? "★" : "☆"}</button></td>
        </tr>`,
      )
      .join("");

    tbody.querySelectorAll<HTMLInputElement>(".row-select").forEach((box) => {
      box.addEventListener("change", () => {
        const id = box.closest("tr")?.dataset.hostId;
        if (!id) return;
        if (box.checked) this.selected.add(id);
        else this.selected.delete(id);
        this.renderSelectionBar();
      });
    });
    tbody.querySelectorAll<HTMLButtonElement>(".fav-toggle").forEach((button) => {
      button.addEventListener("click", () => {
        const id = button.closest("tr")?.dataset.hostId;
        const host = this.hosts.find((h) => h.id === id);
        if (!host) return;
        void setHostFavorite(host.id, !host.favorite, host.updatedAt)
          .then(() => this.refresh())
          .catch((error) => this.reportError(String(error)));
      });
    });
    tbody.querySelectorAll<HTMLButtonElement>(".host-connect").forEach((button) => {
      button.addEventListener("click", () => {
        const id = button.closest("tr")?.dataset.hostId;
        const host = this.hosts.find((entry) => entry.id === id);
        if (host) this.callbacks.onConnect?.(host);
      });
    });
    tbody.querySelectorAll<HTMLButtonElement>(".host-sftp").forEach((button) => {
      button.addEventListener("click", () => {
        const id = button.closest("tr")?.dataset.hostId;
        const host = this.hosts.find((entry) => entry.id === id);
        if (host) this.callbacks.onSftp?.(host);
      });
    });
    tbody.querySelectorAll<HTMLButtonElement>(".host-edit").forEach((button) => {
      button.addEventListener("click", () => {
        const id = button.closest("tr")?.dataset.hostId;
        const host = this.hosts.find((entry) => entry.id === id);
        if (host) this.openHostForm(host);
      });
    });
    tbody.querySelectorAll<HTMLButtonElement>(".host-duplicate").forEach((button) => {
      button.addEventListener("click", () => {
        const id = button.closest("tr")?.dataset.hostId;
        const host = this.hosts.find((entry) => entry.id === id);
        if (host) void this.duplicateHostRow(host);
      });
    });
    tbody.querySelectorAll<HTMLButtonElement>(".host-delete").forEach((button) => {
      button.addEventListener("click", () => {
        const id = button.closest("tr")?.dataset.hostId;
        const host = this.hosts.find((entry) => entry.id === id);
        if (host) void this.deleteHostRow(host);
      });
    });
  }

  private renderSelectionBar(): void {
    const bar = this.q<HTMLElement>("#host-selection-bar");
    if (this.selected.size === 0) {
      bar.textContent = "未选择主机";
      return;
    }
    bar.innerHTML = `
      <span>已选择 ${this.selected.size} 台</span>
      <button id="batch-preview" type="button">预览批量操作</button>
      <button id="batch-delete" type="button">删除所选</button>
      <span id="batch-message" role="status"></span>`;

    this.q<HTMLButtonElement>("#batch-preview").addEventListener("click", () => {
      void batchHosts([...this.selected], "favorite")
        .then((preview) => {
          this.q<HTMLElement>("#batch-message").textContent = preview;
        })
        .catch((error) => this.reportError(String(error)));
    });
    this.q<HTMLButtonElement>("#batch-delete").addEventListener("click", () => {
      // Show the exact objects + impact from the backend before asking for
      // confirmation (RT-05-08). The preview covers the *delete* action,
      // not just favorites.
      const message = this.q<HTMLElement>("#batch-message");
      void batchHosts([...this.selected], "delete")
        .then((preview) => {
          message.textContent = `${preview} 确认删除？再次点击删除以确认。`;
        })
        .catch((error) => {
          message.textContent = "无法预览删除操作。";
          this.reportError(String(error));
        });
      const confirm = this.q<HTMLButtonElement>("#batch-delete");
      confirm.onclick = () => {
        const targets = selectionTargets(this.hosts, this.selected);
        void deleteHosts(targets)
          .then(() => {
            this.selected.clear();
            return this.refresh();
          })
          .catch((error) => this.reportError(String(error)));
      };
    });
  }

  private reportError(message: string): void {
    const bar = this.q<HTMLElement>("#host-selection-bar");
    const span = document.createElement("span");
    span.className = "error";
    span.setAttribute("role", "alert");
    span.textContent = `操作失败: ${message}`;
    bar.append(span);
  }

  // ------------------------------------------------- 新建 / 编辑 / 复制 / 删除

  private setStatus(message: string): void {
    const status = this.root.querySelector<HTMLElement>("#host-status");
    if (status) status.textContent = message;
  }

  /** 打开新建（host=null）或编辑主机表单；校验失败保留对话框并聚焦字段。 */
  private openHostForm(host: HostView | null): void {
    const dialog = this.q<HTMLDialogElement>("#host-form-dialog");
    const values = valuesFromHost(host);
    const editing = host !== null;
    dialog.innerHTML = `
      <form id="host-form" method="dialog" novalidate>
        <h3>${editing ? "编辑主机" : "新建主机"}</h3>
        <label>名称
          <input id="host-form-name" type="text" autocomplete="off" maxlength="255" value="${escapeAttr(values.name)}" />
        </label>
        <label>地址（主机名或 IP）
          <input id="host-form-address" type="text" autocomplete="off" spellcheck="false" maxlength="255"
                 placeholder="例如 192.168.1.10 或 server.example.com" value="${escapeAttr(values.address)}" />
        </label>
        <label>端口
          <input id="host-form-port" type="number" inputmode="numeric" min="1" max="65535" step="1" value="${escapeAttr(values.port)}" />
        </label>
        <label>用户名
          <input id="host-form-username" type="text" autocomplete="off" spellcheck="false" maxlength="255" value="${escapeAttr(values.username)}" />
        </label>
        <label>标签（可选，逗号分隔）
          <input id="host-form-tags" type="text" autocomplete="off" placeholder="例如 prod, web" value="${escapeAttr(values.tags)}" />
        </label>
        <label class="host-form-check">
          <input id="host-form-favorite" type="checkbox" ${values.favorite ? "checked" : ""} /> 收藏该主机
        </label>
        <p id="host-form-error" class="connect-error" role="alert" aria-live="assertive"></p>
        <menu>
          <button id="host-form-cancel" type="button">取消</button>
          <button id="host-form-submit" type="submit" class="button">${editing ? "保存" : "创建"}</button>
        </menu>
      </form>`;
    dialog.querySelector<HTMLButtonElement>("#host-form-cancel")!.addEventListener("click", () => {
      if (dialog.open) dialog.close();
    });
    dialog.addEventListener(
      "close",
      () => {
        dialog.innerHTML = "";
      },
      { once: true },
    );
    dialog.querySelector<HTMLFormElement>("#host-form")!.addEventListener("submit", (event) => {
      event.preventDefault();
      void this.submitHostForm(host, dialog);
    });
    dialog.showModal();
    dialog.querySelector<HTMLInputElement>("#host-form-name")?.focus();
  }

  private readHostForm(dialog: HTMLDialogElement): HostFormValues {
    return {
      name: dialog.querySelector<HTMLInputElement>("#host-form-name")?.value ?? "",
      address: dialog.querySelector<HTMLInputElement>("#host-form-address")?.value ?? "",
      port: dialog.querySelector<HTMLInputElement>("#host-form-port")?.value ?? "",
      username: dialog.querySelector<HTMLInputElement>("#host-form-username")?.value ?? "",
      tags: dialog.querySelector<HTMLInputElement>("#host-form-tags")?.value ?? "",
      favorite: dialog.querySelector<HTMLInputElement>("#host-form-favorite")?.checked ?? false,
    };
  }

  private async submitHostForm(host: HostView | null, dialog: HTMLDialogElement): Promise<void> {
    const errorEl = dialog.querySelector<HTMLElement>("#host-form-error");
    const submit = dialog.querySelector<HTMLButtonElement>("#host-form-submit");
    const setError = (message: string): void => {
      if (errorEl) errorEl.textContent = message;
    };
    const result = buildHostInput(host, this.readHostForm(dialog), makeHostId);
    if (!result.ok) {
      setError(result.message);
      dialog.querySelector<HTMLInputElement>(`#host-form-${result.field}`)?.focus();
      return;
    }
    if (submit) {
      submit.disabled = true;
      submit.textContent = host ? "保存中…" : "创建中…";
    }
    setError("");
    try {
      if (host) await updateHost(result.input, host.updatedAt);
      else await createHost(result.input);
      if (dialog.open) dialog.close();
      await this.refresh();
      this.setStatus(host ? `已保存主机“${result.input.name}”` : `已创建主机“${result.input.name}”`);
    } catch (error) {
      setError(describeHostSaveError(error));
      // 并发冲突或后端状态变化时刷新列表，让用户看到最新数据后再重试。
      void this.refresh();
    } finally {
      if (submit) {
        submit.disabled = false;
        submit.textContent = host ? "保存" : "创建";
      }
    }
  }

  /** 复制主机：默认名“<原名> 副本”，可修改；不继承凭据引用与连接历史。 */
  private async duplicateHostRow(host: HostView): Promise<void> {
    const raw = window.prompt("复制主机：输入新名称", defaultDuplicateName(host.name));
    if (raw === null) return;
    const validated = validateDuplicateName(raw);
    if (!validated.ok) {
      this.setStatus(validated.message);
      return;
    }
    try {
      await duplicateHost(host.id, makeHostId(), validated.name);
      await this.refresh();
      this.setStatus(`已复制为“${validated.name}”（不继承凭据引用与连接历史）`);
    } catch (error) {
      this.setStatus(describeHostSaveError(error));
    }
  }

  /** 删除单台主机：仅移除本地配置，活动会话不自动断开/重连。 */
  private async deleteHostRow(host: HostView): Promise<void> {
    const confirmed = window.confirm(
      `删除主机“${host.name}”（${host.address}:${host.port}）？\n\n` +
        "仅删除本地配置；已打开的终端/SFTP 会话不会自动断开，但不会自动重连。此操作不可撤销。",
    );
    if (!confirmed) return;
    try {
      await deleteHosts([[host.id, host.updatedAt]]);
      this.selected.delete(host.id);
      await this.refresh();
      this.setStatus(`已删除主机“${host.name}”`);
    } catch (error) {
      this.setStatus(describeHostSaveError(error));
    }
  }

  private q<T extends Element>(selector: string): T {
    const element = this.root.querySelector<T>(selector);
    if (!element) throw new Error(`missing element: ${selector}`);
    return element;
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
