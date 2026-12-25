//! 左侧主机导航栏（三栏布局 · 左栏）：
//! 应用标识 + 搜索 + 新建主机；分组 → IP 主机 → 子会话（独立 SSH 会话）树；
//! 收藏置顶；FP 排序/仅收藏/批量操作；折叠为窄图标栏。
//!
//! 主机/分组数据经 services/tauri_api/hosts.ts；会话与展开/折叠/当前选中由
//! WorkspaceStore 管理；本组件只负责渲染、对话框与调用 IPC。

import { icon } from "../../components/icons";
import { openMenu } from "../../components/menu";
import { confirmAction, promptText } from "../../components/uiDialog";
import {
  batchHosts,
  createGroup,
  deleteGroup,
  deleteHosts,
  duplicateHost,
  renameGroup,
  setHostFavorite,
  type GroupView,
  type HostView,
  type SortField,
} from "../../services/tauri_api/hosts";
import {
  buildSidebarTree,
  DEFAULT_SIDEBAR_FILTERS,
  displayHostAddress,
  type SidebarFilters,
  type SidebarSection,
} from "../../stores/sidebarTree";
import {
  defaultDuplicateName,
  makeHostId,
  validateDuplicateName,
  describeHostSaveError,
} from "../../stores/hostForm";
import { reconcileSelection, selectionTargets } from "../../stores/hostList";
import { sanitizeSessionName } from "../../stores/workspace";
import { nextSessionName } from "../../stores/workspace";
import type { WorkspaceStore } from "../../stores/workspaceStore";
import { aggregateHostStatus, type SessionLiveStatus } from "../../stores/sessionStatus";
import { openHostFormDialog, type HostFormCredentials } from "./hostFormDialog";

export interface HostSidebarCallbacks {
  /** 主机/分组数据变更后由主控制器重新加载并回填 setData。 */
  onDataChanged: () => Promise<void>;
  /** 新建会话后请求打开连接对话框。 */
  onConnectSession: (hostId: string, sessionId: string) => void;
  /** 新建主机后请求自动创建子标签并连接（带新建时填写的密码/保存选择）。 */
  onHostCreated: (hostId: string, credentials: HostFormCredentials | null) => void;
  /** 会话被删除（断开活动连接由终端工作区处理）。 */
  onSessionRemoved: (hostId: string, sessionId: string) => void;
  /** 主机被删除（断开/清理工作区由主控制器处理）。 */
  onHostsRemoved: (hostIds: string[]) => void;
  onOpenSettings: () => void;
}

const SORT_OPTIONS: Array<{ value: SortField; label: string }> = [
  { value: "address", label: "按地址" },
  { value: "name", label: "按名称" },
  { value: "port", label: "按端口" },
  { value: "username", label: "按用户名" },
  { value: "last_connected", label: "按最近连接" },
  { value: "favorite", label: "按收藏" },
];

export class HostSidebar {
  private readonly root: HTMLElement;
  private readonly store: WorkspaceStore;
  private readonly callbacks: HostSidebarCallbacks;
  private hosts: HostView[] = [];
  private groups: GroupView[] = [];
  private live = new Map<string, SessionLiveStatus>();
  private filters: SidebarFilters = { ...DEFAULT_SIDEBAR_FILTERS };
  private batchMode = false;
  private selected = new Set<string>();
  private statusTimer: number | null = null;
  private statusMessage = "";
  private statusKind: "info" | "error" = "info";
  private unsubscribe: (() => void) | null = null;
  private lastCollapsed = false;

  constructor(root: HTMLElement, store: WorkspaceStore, callbacks: HostSidebarCallbacks) {
    this.root = root;
    this.store = store;
    this.callbacks = callbacks;
    this.lastCollapsed = store.get().leftCollapsed;
    this.unsubscribe = store.subscribe(() => this.handleStoreChange());
    this.bindTreeEvents();
  }

  dispose(): void {
    this.unsubscribe?.();
    this.unsubscribe = null;
    if (this.statusTimer !== null) window.clearTimeout(this.statusTimer);
  }

  setData(hosts: HostView[], groups: GroupView[]): void {
    this.hosts = hosts;
    this.groups = groups;
    this.reconcileBatchSelection();
    if (this.store.get().leftCollapsed) {
      this.renderRail();
    } else if (!this.root.querySelector(".host-tree")) {
      this.render();
    } else {
      this.renderTree();
    }
  }

  setLiveStatuses(statuses: Map<string, SessionLiveStatus>): void {
    this.live = new Map(statuses);
    if (!this.root.querySelector(".host-tree")) return;
    this.renderTree();
  }

  private handleStoreChange(): void {
    const collapsed = this.store.get().leftCollapsed;
    if (collapsed !== this.lastCollapsed) {
      this.lastCollapsed = collapsed;
      this.render();
    } else if (!collapsed) {
      this.renderTree();
    }
  }

  private notify(message: string, kind: "info" | "error" = "info"): void {
    this.statusMessage = message;
    this.statusKind = kind;
    const element = this.root.querySelector<HTMLElement>("#side-status");
    if (element) {
      element.textContent = message;
      element.className = `side-status ${kind}`;
      element.hidden = false;
    }
    if (this.statusTimer !== null) window.clearTimeout(this.statusTimer);
    this.statusTimer = window.setTimeout(() => {
      this.statusMessage = "";
      const current = this.root.querySelector<HTMLElement>("#side-status");
      if (current) {
        current.textContent = "";
        current.hidden = true;
      }
    }, 4500);
  }

  // ---------------------------------------------------------------- 渲染

  private render(): void {
    const ws = this.store.get();
    this.root.classList.toggle("collapsed", ws.leftCollapsed);
    if (ws.leftCollapsed) {
      this.renderRail();
      return;
    }
    this.root.innerHTML = `
      <div class="side-inner">
        <header class="side-brand">
          <span class="brand-mark" aria-hidden="true">${icon("logo", 22)}</span>
          <span class="brand-name">Auronex SSH</span>
          <button type="button" class="icon-btn" id="left-collapse" title="折叠主机栏" aria-label="折叠主机栏">${icon("chevronsLeft", 16)}</button>
        </header>
        <div class="side-search-row">
          <label class="side-search">
            <span class="side-search-icon" aria-hidden="true">${icon("search", 14)}</span>
            <input id="host-search" type="search" autocomplete="off" spellcheck="false"
                   placeholder="搜索主机 / IP / 标签" aria-label="搜索主机"
                   value="${escapeAttr(this.filters.text)}" />
          </label>
          <button type="button" class="icon-btn ${this.filters.favoritesOnly ? "active" : ""}" id="fav-filter"
                  title="仅显示收藏" aria-label="仅显示收藏" aria-pressed="${this.filters.favoritesOnly}">${icon(this.filters.favoritesOnly ? "starFilled" : "star", 15)}</button>
        </div>
        <div class="side-actions">
          <button type="button" class="btn btn-primary side-new-btn" id="new-host">${icon("plus", 15)}<span>新建 SSH 主机</span></button>
          <button type="button" class="icon-btn ${this.batchMode ? "active" : ""}" id="batch-toggle"
                  title="批量操作" aria-label="批量操作" aria-pressed="${this.batchMode}">${icon("batch", 16)}</button>
          <button type="button" class="icon-btn" id="sort-toggle" title="排序方式" aria-label="排序方式">${icon("sort", 16)}</button>
        </div>
        <div id="batch-bar" class="batch-bar" hidden></div>
        <div class="host-tree" id="host-tree" role="tree" aria-label="主机导航"></div>
        <p id="side-status" class="side-status ${this.statusKind}" role="status" aria-live="polite" ${this.statusMessage ? "" : "hidden"}>${escapeHtml(this.statusMessage)}</p>
        <footer class="side-footer">
          <button type="button" class="side-footer-btn" id="open-settings">${icon("settings", 15)}<span>设置与帮助</span></button>
          <span class="side-version">v0.1.0</span>
        </footer>
      </div>`;

    const collapse = this.root.querySelector<HTMLButtonElement>("#left-collapse");
    collapse?.addEventListener("click", () => this.store.setLeftCollapsed(true));
    this.root.querySelector<HTMLButtonElement>("#new-host")?.addEventListener("click", () => {
      this.openHostForm(null, null);
    });
    this.root.querySelector<HTMLButtonElement>("#open-settings")?.addEventListener("click", () => {
      this.callbacks.onOpenSettings();
    });
    const search = this.root.querySelector<HTMLInputElement>("#host-search")!;
    search.addEventListener("input", () => {
      this.filters = { ...this.filters, text: search.value };
      this.renderTree();
    });
    this.root.querySelector<HTMLButtonElement>("#fav-filter")?.addEventListener("click", () => {
      this.filters = { ...this.filters, favoritesOnly: !this.filters.favoritesOnly };
      this.render();
    });
    this.root.querySelector<HTMLButtonElement>("#batch-toggle")?.addEventListener("click", () => {
      this.batchMode = !this.batchMode;
      if (!this.batchMode) this.selected.clear();
      this.render();
    });
    this.root.querySelector<HTMLButtonElement>("#sort-toggle")?.addEventListener("click", (event) => {
      const anchor = event.currentTarget as HTMLElement;
      const items = [
        ...SORT_OPTIONS.map((option) => ({
          label: option.label,
          checked: this.filters.sortField === option.value,
          onSelect: () => {
            this.filters = { ...this.filters, sortField: option.value };
            this.renderTree();
          },
        })),
        { label: "", separator: true, onSelect: () => undefined },
        {
          label: "升序（A → Z / 小 → 大）",
          checked: !this.filters.descending,
          onSelect: () => {
            this.filters = { ...this.filters, descending: false };
            this.renderTree();
          },
        },
        {
          label: "降序（Z → A / 大 → 小）",
          checked: this.filters.descending,
          onSelect: () => {
            this.filters = { ...this.filters, descending: true };
            this.renderTree();
          },
        },
      ];
      openMenu(anchor, items);
    });
    this.renderTree();
  }

  private renderRail(): void {
    this.root.classList.add("collapsed");
    this.root.innerHTML = `
      <div class="rail-inner" aria-label="主机栏（已折叠）">
        <button type="button" class="rail-btn rail-brand" id="left-expand" title="展开主机栏" aria-label="展开主机栏">${icon("logo", 22)}</button>
        <span class="rail-divider"></span>
        <button type="button" class="rail-btn active" id="rail-hosts" title="主机" aria-label="主机">${icon("server", 18)}</button>
        <button type="button" class="rail-btn" id="rail-new-host" title="新建 SSH 主机" aria-label="新建 SSH 主机">${icon("plus", 18)}</button>
        <span class="rail-spacer"></span>
        <button type="button" class="rail-btn" id="rail-settings" title="设置与帮助" aria-label="设置与帮助">${icon("settings", 18)}</button>
      </div>`;
    this.root.querySelector<HTMLButtonElement>("#left-expand")?.addEventListener("click", () => {
      this.store.setLeftCollapsed(false);
    });
    this.root.querySelector<HTMLButtonElement>("#rail-hosts")?.addEventListener("click", () => {
      this.store.setLeftCollapsed(false);
    });
    this.root.querySelector<HTMLButtonElement>("#rail-new-host")?.addEventListener("click", () => {
      this.store.setLeftCollapsed(false);
      window.setTimeout(() => this.openHostForm(null, null), 0);
    });
    this.root.querySelector<HTMLButtonElement>("#rail-settings")?.addEventListener("click", () => {
      this.callbacks.onOpenSettings();
    });
  }

  // ---------------------------------------------------------------- 树渲染

  private reconcileBatchSelection(): void {
    if (!this.batchMode) return;
    const visible = new Set(this.hosts.map((host) => host.id));
    this.selected = reconcileSelection(this.selected, visible);
  }

  private renderTree(): void {
    const tree = this.root.querySelector<HTMLElement>("#host-tree");
    if (!tree) return;
    const active = document.activeElement as HTMLElement | null;
    const focusKey = active?.dataset?.focusKey;
    const scrollTop = tree.scrollTop;
    const ws = this.store.get();
    const sections = buildSidebarTree(this.hosts, this.groups, this.filters);
    const hasFilter = this.filters.text.trim().length > 0 || this.filters.favoritesOnly;
    const visibleIds = new Set(sections.flatMap((section) => section.hosts.map((host) => host.id)));
    this.selected = reconcileSelection(this.selected, visibleIds);

    if (this.hosts.length === 0) {
      tree.innerHTML = `
        <div class="tree-empty">
          <span class="tree-empty-icon">${icon("server", 26)}</span>
          <p>还没有 SSH 主机</p>
          <span>点击上方“新建 SSH 主机”，添加你的第一台服务器。</span>
        </div>`;
      this.renderBatchBar();
      return;
    }
    const displayed = sections.filter(
      (section) => !hasFilter || section.kind !== "group" || section.hosts.length > 0,
    );
    const totalHosts = displayed.reduce((sum, section) => sum + section.hosts.length, 0);
    if (totalHosts === 0) {
      tree.innerHTML = `
        <div class="tree-empty">
          <span class="tree-empty-icon">${icon("search", 26)}</span>
          <p>${hasFilter ? "未找到匹配的主机" : "暂无主机"}</p>
          <span>${hasFilter ? "尝试更换关键词，或关闭“仅收藏”筛选。" : "点击“新建 SSH 主机”开始。"}</span>
          ${hasFilter ? `<button type="button" class="btn btn-ghost btn-sm" data-action="clear-filters">清除筛选</button>` : ""}
        </div>`;
      this.renderBatchBar();
      return;
    }

    tree.innerHTML = displayed.map((section) => this.renderSection(section, ws)).join("");
    tree.scrollTop = scrollTop;
    this.renderBatchBar();
    if (focusKey) {
      tree.querySelector<HTMLElement>(`[data-focus-key="${cssEscape(focusKey)}"]`)?.focus();
    }
  }

  private renderSection(section: SidebarSection, ws: ReturnType<WorkspaceStore["get"]>): string {
    const collapsed = ws.collapsedGroups.includes(section.key);
    const isGroup = section.kind === "group";
    const titleIcon =
      section.kind === "favorites"
        ? icon("starFilled", 13)
        : section.kind === "ungrouped"
          ? icon("folderOpen", 14)
          : icon(collapsed ? "folder" : "folderOpen", 14);
    const actions = `
      <span class="section-actions">
        <button type="button" class="icon-btn sm" data-action="section-new-host"
                data-group-id="${escapeAttr(section.groupId ?? "")}" data-focus-key="section-new:${escapeAttr(section.key)}"
                title="在此分组新建主机" aria-label="在${escapeAttr(section.title)}新建主机">${icon("plus", 13)}</button>
        ${isGroup ? `<button type="button" class="icon-btn sm" data-action="section-more" data-group-id="${escapeAttr(section.groupId ?? "")}" data-focus-key="section-more:${escapeAttr(section.key)}" title="分组操作" aria-label="${escapeAttr(section.title)}分组操作">${icon("more", 14)}</button>` : ""}
      </span>`;
    const body = collapsed
      ? ""
      : section.hosts.length === 0
        ? `<div class="group-empty">暂无主机${isGroup ? "，点击右侧 + 添加" : ""}</div>`
        : section.hosts.map((host) => this.renderHost(host, ws, section)).join("");
    return `
      <section class="tree-section" data-section-key="${escapeAttr(section.key)}">
        <div class="section-head" role="treeitem" aria-expanded="${!collapsed}">
          <button type="button" class="section-toggle" data-action="section-toggle" data-section-key="${escapeAttr(section.key)}"
                  aria-label="${collapsed ? "展开" : "折叠"}${escapeAttr(section.title)}" data-focus-key="section-toggle:${escapeAttr(section.key)}">
            ${icon(collapsed ? "chevronRight" : "chevronDown", 14)}
          </button>
          <span class="section-icon ${section.kind}">${titleIcon}</span>
          <span class="section-title" title="${escapeAttr(section.title)}">${escapeHtml(section.title)}</span>
          <span class="section-count">${section.hosts.length}</span>
          ${actions}
        </div>
        ${body}
      </section>`;
  }

  private renderHost(
    host: HostView,
    ws: ReturnType<WorkspaceStore["get"]>,
    section: SidebarSection,
  ): string {
    const sessions = ws.sessionsByHost[host.id] ?? [];
    const expanded = ws.expandedHosts.includes(host.id);
    const isActiveHost = ws.activeHostId === host.id;
    const activeSession = ws.activeSessionByHost[host.id] ?? null;
    const statuses = sessions.map(
      (session) => this.live.get(`${host.id}:${session.id}`) ?? "idle",
    );
    const aggregate = aggregateHostStatus(statuses);
    const address = displayHostAddress(host.address);
    const alias = host.name && host.name !== host.address ? host.name : "";
    const checked = this.selected.has(host.id);

    const sessionRows = sessions
      .map((session) => {
        const key = `${host.id}:${session.id}`;
        const status = this.live.get(key) ?? "idle";
        const isActive = isActiveHost && activeSession === session.id;
        const selectedInActive = isActive && status !== "idle";
        return `
          <div class="session-row ${isActive ? "active" : ""} ${selectedInActive ? "session-active" : ""}"
               role="treeitem" aria-selected="${isActive}" tabindex="0"
               data-action="session-open" data-host-id="${escapeAttr(host.id)}" data-session-id="${escapeAttr(session.id)}"
               data-focus-key="session:${escapeAttr(key)}" title="${escapeAttr(session.name)} · ${statusTitle(status)}">
            <span class="session-branch" aria-hidden="true"></span>
            <span class="session-dot status-${status}" aria-hidden="true"></span>
            <span class="session-name">${escapeHtml(session.name)}</span>
            <span class="session-actions">
              <button type="button" class="icon-btn sm" data-action="session-duplicate" data-host-id="${escapeAttr(host.id)}" data-session-id="${escapeAttr(session.id)}"
                      data-focus-key="duplicate:${escapeAttr(key)}" title="复制子标签" aria-label="复制子标签 ${escapeAttr(session.name)}">${icon("copy", 12)}</button>
              <button type="button" class="icon-btn sm" data-action="session-rename" data-host-id="${escapeAttr(host.id)}" data-session-id="${escapeAttr(session.id)}"
                      data-focus-key="rename:${escapeAttr(key)}" title="重命名子标签" aria-label="重命名子标签 ${escapeAttr(session.name)}">${icon("edit", 12)}</button>
              <button type="button" class="icon-btn sm" data-action="session-delete" data-host-id="${escapeAttr(host.id)}" data-session-id="${escapeAttr(session.id)}"
                      data-focus-key="delete:${escapeAttr(key)}" title="删除子标签" aria-label="删除子标签 ${escapeAttr(session.name)}">${icon("close", 12)}</button>
            </span>
          </div>`;
      })
      .join("");

    const sessionsBlock = expanded
      ? sessions.length > 0
        ? `<div class="session-list" role="group" aria-label="${escapeAttr(address)} 的会话">${sessionRows}</div>`
        : `<div class="session-empty">暂无子标签，点击 <strong>+</strong> 创建独立 SSH 会话</div>`
      : "";

    return `
      <div class="host-node ${isActiveHost ? "active" : ""} ${expanded ? "expanded" : ""}"
           data-host-id="${escapeAttr(host.id)}" data-section="${escapeAttr(section.key)}">
        <div class="host-row" role="treeitem" aria-expanded="${expanded}" aria-selected="${isActiveHost}">
          ${this.batchMode
            ? `<input type="checkbox" class="host-check" data-action="batch-check" data-host-id="${escapeAttr(host.id)}" ${checked ? "checked" : ""} aria-label="选择主机 ${escapeAttr(address)}" data-focus-key="check:${escapeAttr(host.id)}" />`
            : ""}
          <button type="button" class="tree-toggle" data-action="host-toggle" data-host-id="${escapeAttr(host.id)}"
                  aria-label="${expanded ? "折叠" : "展开"} ${escapeAttr(address)}" data-focus-key="toggle:${escapeAttr(host.id)}">
            ${icon(expanded ? "chevronDown" : "chevronRight", 13)}
          </button>
          <span class="host-icon" aria-hidden="true">${icon("server", 15)}</span>
          <button type="button" class="host-main" data-action="host-open" data-host-id="${escapeAttr(host.id)}" data-focus-key="host:${escapeAttr(host.id)}"
                  title="${escapeAttr(`${address}${alias ? " · " + alias : ""}（${host.username}@${host.address}:${host.port}）`)}">
            <span class="host-addr">${escapeHtml(address)}</span>
            ${alias ? `<span class="host-alias">${escapeHtml(alias)}</span>` : ""}
          </button>
          <span class="host-live status-${aggregate}" title="${statusTitle(aggregate)}" aria-label="${statusTitle(aggregate)}"></span>
          ${host.favorite ? `<span class="host-fav-mark" title="已收藏">${icon("starFilled", 12)}</span>` : ""}
          ${
            this.batchMode
              ? ""
              : `<span class="host-actions">
            <button type="button" class="icon-btn sm" data-action="host-new-session" data-host-id="${escapeAttr(host.id)}"
                    data-focus-key="new-session:${escapeAttr(host.id)}" title="新建会话" aria-label="为 ${escapeAttr(address)} 新建会话">${icon("plus", 14)}</button>
            <button type="button" class="icon-btn sm" data-action="host-edit" data-host-id="${escapeAttr(host.id)}"
                    data-focus-key="edit:${escapeAttr(host.id)}" title="编辑主机" aria-label="编辑主机 ${escapeAttr(address)}">${icon("edit", 13)}</button>
            <button type="button" class="icon-btn sm" data-action="host-more" data-host-id="${escapeAttr(host.id)}"
                    data-focus-key="more:${escapeAttr(host.id)}" title="更多操作" aria-label="${escapeAttr(address)} 更多操作">${icon("more", 14)}</button>
          </span>`
          }
        </div>
        ${sessionsBlock}
      </div>`;
  }

  private renderBatchBar(): void {
    const bar = this.root.querySelector<HTMLElement>("#batch-bar");
    if (!bar) return;
    if (!this.batchMode) {
      bar.hidden = true;
      bar.innerHTML = "";
      return;
    }
    bar.hidden = false;
    bar.innerHTML = `
      <span class="batch-count">已选 <strong>${this.selected.size}</strong> 台</span>
      <span class="batch-spacer"></span>
      <button type="button" class="btn btn-ghost btn-sm" data-batch="favorite" ${this.selected.size === 0 ? "disabled" : ""}>${icon("star", 13)} 收藏</button>
      <button type="button" class="btn btn-ghost btn-sm danger" data-batch="delete" ${this.selected.size === 0 ? "disabled" : ""}>${icon("trash", 13)} 删除</button>
      <button type="button" class="icon-btn sm" data-batch="exit" title="退出批量模式" aria-label="退出批量模式">${icon("close", 13)}</button>`;
    bar.querySelectorAll<HTMLButtonElement>("[data-batch]").forEach((button) => {
      button.addEventListener("click", () => {
        const action = button.dataset.batch;
        if (action === "exit") {
          this.batchMode = false;
          this.selected.clear();
          this.render();
        } else if (action === "favorite") {
          void this.batchFavorite();
        } else if (action === "delete") {
          void this.batchDelete();
        }
      });
    });
  }

  // ---------------------------------------------------------------- 事件绑定（树内委托）

  bindTreeEvents(): void {
    if (this.root.dataset.treeBound === "1") return;
    this.root.dataset.treeBound = "1";
    this.root.addEventListener("click", (event) => {
      const target = event.target as HTMLElement;
      if (target.closest(".host-check")) return;
      const actionEl = target.closest<HTMLElement>("[data-action]");
      if (!actionEl || !this.root.contains(actionEl)) return;
      const action = actionEl.dataset.action;
      const hostId = actionEl.dataset.hostId ?? "";
      const sessionId = actionEl.dataset.sessionId ?? "";
      const host = this.hosts.find((entry) => entry.id === hostId);
      switch (action) {
        case "section-toggle":
          this.store.toggleGroupCollapsed(actionEl.dataset.sectionKey ?? "");
          break;
        case "clear-filters":
          this.filters = { ...this.filters, text: "", favoritesOnly: false };
          this.render();
          break;
        case "section-new-host":
          this.openHostForm(null, actionEl.dataset.groupId || null);
          break;
        case "section-more":
          this.openSectionMenu(actionEl, actionEl.dataset.groupId ?? "");
          break;
        case "host-toggle":
          this.store.toggleHostExpanded(hostId);
          break;
        case "host-open":
          this.store.openHost(hostId);
          break;
        case "host-new-session":
          void this.promptNewSession(hostId);
          break;
        case "host-edit":
          if (host) this.openHostForm(host, null);
          break;
        case "host-more":
          if (host) this.openHostMenu(actionEl, host);
          break;
        case "session-open":
          this.store.openSession(hostId, sessionId);
          break;
        case "session-duplicate":
          this.duplicateSession(hostId, sessionId);
          break;
        case "session-rename":
          void this.promptRenameSession(hostId, sessionId);
          break;
        case "session-delete":
          void this.confirmDeleteSession(hostId, sessionId);
          break;
        default:
          break;
      }
    });
    this.root.addEventListener("change", (event) => {
      const target = event.target as HTMLElement;
      if (!target.classList.contains("host-check")) return;
      const hostId = target.dataset.hostId ?? "";
      const input = target as HTMLInputElement;
      if (input.checked) this.selected.add(hostId);
      else this.selected.delete(hostId);
      this.renderBatchBar();
    });
    this.root.addEventListener("keydown", (event) => {
      const target = event.target as HTMLElement;
      if (!target.classList.contains("session-row")) return;
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        this.store.openSession(target.dataset.hostId ?? "", target.dataset.sessionId ?? "");
      }
    });
  }

  // ---------------------------------------------------------------- 菜单/操作

  private openHostMenu(anchor: HTMLElement, host: HostView): void {
    openMenu(anchor, [
      { label: "新建会话", icon: "plus", onSelect: () => void this.promptNewSession(host.id) },
      { label: "编辑主机", icon: "edit", onSelect: () => this.openHostForm(host, null) },
      { label: "复制主机", icon: "copy", onSelect: () => void this.duplicateHostFlow(host) },
      {
        label: host.favorite ? "取消收藏" : "收藏主机",
        icon: host.favorite ? "star" : "starFilled",
        onSelect: () => void this.toggleFavorite(host),
      },
      { label: "", separator: true, onSelect: () => undefined },
      {
        label: "删除主机",
        icon: "trash",
        danger: true,
        onSelect: () => void this.deleteHostFlow(host),
      },
    ]);
  }

  private openSectionMenu(anchor: HTMLElement, groupId: string): void {
    const group = this.groups.find((entry) => entry.id === groupId);
    if (!group) return;
    openMenu(anchor, [
      {
        label: "新建主机到此分组",
        icon: "plus",
        onSelect: () => this.openHostForm(null, group.id),
      },
      { label: "重命名分组", icon: "edit", onSelect: () => void this.renameGroupFlow(group) },
      { label: "", separator: true, onSelect: () => undefined },
      {
        label: "删除分组",
        icon: "trash",
        danger: true,
        onSelect: () => void this.deleteGroupFlow(group),
      },
    ]);
  }

  private openHostForm(host: HostView | null, initialGroupId: string | null): void {
    openHostFormDialog({
      host,
      groups: this.groups,
      initialGroupId,
      createGroup: (name) => this.createGroupFlow(name),
      onSaved: async (saved, created, credentials) => {
        await this.callbacks.onDataChanged();
        if (created) {
          this.store.openHost(saved.id);
          this.callbacks.onHostCreated(saved.id, credentials ?? null);
          this.notify(
            `已创建主机“${displayHostAddress(saved.address)}”${credentials ? "，正在连接 SSH…" : ""}`,
          );
        } else {
          this.notify(`已保存主机“${displayHostAddress(saved.address)}”`);
        }
      },
    });
  }

  /** 外部（主机标签“+”/折叠栏）请求打开发起新建主机表单。 */
  openNewHostForm(groupId: string | null = null): void {
    this.openHostForm(null, groupId);
  }

  private async createGroupFlow(rawName: string): Promise<GroupView | null> {
    const name = rawName.trim();
    if (!name) return null;
    try {
      const created = await createGroup(makeHostId(), name);
      await this.callbacks.onDataChanged();
      return created;
    } catch (error) {
      this.notify(`创建分组失败：${describeHostSaveError(error)}`, "error");
      return null;
    }
  }

  private async renameGroupFlow(group: GroupView): Promise<void> {
    const name = await promptText({
      title: "重命名分组",
      label: "分组名称",
      initial: group.name,
      confirmLabel: "保存",
      maxLength: 255,
      validate: (value) =>
        value.length > 255 ? "分组名称不能超过 255 个字符" : null,
    });
    if (name === null || name === group.name) return;
    try {
      await renameGroup(group.id, name, group.updatedAt);
      await this.callbacks.onDataChanged();
      this.notify(`已重命名分组为“${name}”`);
    } catch (error) {
      this.notify(`重命名失败：${describeHostSaveError(error)}`, "error");
    }
  }

  private async deleteGroupFlow(group: GroupView): Promise<void> {
    const count = this.hosts.filter((host) => host.groupId === group.id).length;
    const confirmed = await confirmAction({
      title: "删除分组",
      message: `删除分组“${group.name}”？`,
      detail:
        count > 0
          ? `分组内 ${count} 台主机将移入“未分组”，不会被删除；主机的会话定义保留。`
          : "该分组当前没有主机。",
      confirmLabel: "删除分组",
      danger: true,
    });
    if (!confirmed) return;
    try {
      await deleteGroup(group.id, group.updatedAt);
      await this.callbacks.onDataChanged();
      this.notify(`已删除分组“${group.name}”`);
    } catch (error) {
      this.notify(`删除分组失败：${describeHostSaveError(error)}`, "error");
    }
  }

  private async promptNewSession(hostId: string): Promise<void> {
    const host = this.hosts.find((entry) => entry.id === hostId);
    if (!host) return;
    const sessions = this.store.get().sessionsByHost[hostId] ?? [];
    const suggested = nextSessionName(sessions);
    const name = await promptText({
      title: "新建子标签",
      label: "子标签名称",
      initial: suggested,
      placeholder: "例如：标签1、标签2",
      confirmLabel: "创建并连接",
      maxLength: 64,
      hint: "每个子标签是一条独立的 SSH 连接；默认按“标签1、标签2…”命名，可自定义，同一主机下不可重名。",
      validate: (value) => {
        const checked = sanitizeSessionName(value);
        if (!checked.ok) return checked.message;
        if (sessions.some((session) => session.name === checked.name)) {
          return "同一主机下已存在同名子标签";
        }
        return null;
      },
    });
    if (name === null) return;
    const session = this.store.addSession(hostId, name);
    this.callbacks.onConnectSession(hostId, session.id);
  }

  /** 复制指定子标签为下一个默认名称（标签N），并请求连接。 */
  private duplicateSession(hostId: string, sessionId: string): void {
    const sessions = this.store.get().sessionsByHost[hostId] ?? [];
    const source = sessions.find((entry) => entry.id === sessionId);
    if (!source) return;
    const name = nextSessionName(sessions);
    const created = this.store.addSession(hostId, name);
    this.notify(`已复制子标签“${source.name}”为“${name}”`);
    this.callbacks.onConnectSession(hostId, created.id);
  }

  private async promptRenameSession(hostId: string, sessionId: string): Promise<void> {
    const sessions = this.store.get().sessionsByHost[hostId] ?? [];
    const target = sessions.find((session) => session.id === sessionId);
    if (!target) return;
    const name = await promptText({
      title: "重命名子标签",
      label: "子标签名称",
      initial: target.name,
      confirmLabel: "保存",
      maxLength: 64,
      validate: (value) => {
        const checked = sanitizeSessionName(value);
        if (!checked.ok) return checked.message;
        if (sessions.some((session) => session.id !== sessionId && session.name === checked.name)) {
          return "同一主机下已存在同名子标签";
        }
        return null;
      },
    });
    if (name === null || name === target.name) return;
    const result = this.store.renameSession(hostId, sessionId, name);
    if (!result.ok) this.notify(result.message ?? "重命名失败", "error");
  }

  private async confirmDeleteSession(hostId: string, sessionId: string): Promise<void> {
    const session = (this.store.get().sessionsByHost[hostId] ?? []).find(
      (entry) => entry.id === sessionId,
    );
    if (!session) return;
    const confirmed = await confirmAction({
      title: "删除子标签",
      message: `删除子标签“${session.name}”？`,
      detail:
        "仅删除子标签定义；若该子标签正在连接/已连接，将立即断开。不会影响同主机其他子标签与远端数据。",
      confirmLabel: "删除子标签",
      danger: true,
    });
    if (!confirmed) return;
    this.callbacks.onSessionRemoved(hostId, sessionId);
    this.store.removeSession(hostId, sessionId);
  }

  private async toggleFavorite(host: HostView): Promise<void> {
    try {
      await setHostFavorite(host.id, !host.favorite, host.updatedAt);
      await this.callbacks.onDataChanged();
      this.notify(host.favorite ? "已取消收藏" : "已加入收藏");
    } catch (error) {
      this.notify(`操作失败：${describeHostSaveError(error)}`, "error");
    }
  }

  private async duplicateHostFlow(host: HostView): Promise<void> {
    const initial = defaultDuplicateName(host.name || host.address);
    const raw = await promptText({
      title: "复制主机",
      label: "新主机名称",
      initial,
      confirmLabel: "复制",
      maxLength: 255,
      hint: "将复制非敏感配置与分组；不继承已保存的凭据引用与连接历史。",
      validate: (value) => {
        const checked = validateDuplicateName(value);
        return checked.ok ? null : checked.message;
      },
    });
    if (raw === null) return;
    const checked = validateDuplicateName(raw);
    if (!checked.ok) return;
    try {
      await duplicateHost(host.id, makeHostId(), checked.name);
      await this.callbacks.onDataChanged();
      this.notify(`已复制主机为“${checked.name}”`);
    } catch (error) {
      this.notify(`复制失败：${describeHostSaveError(error)}`, "error");
    }
  }

  private async deleteHostFlow(host: HostView): Promise<void> {
    const address = displayHostAddress(host.address);
    const confirmed = await confirmAction({
      title: "删除主机",
      message: `删除主机“${address}”？`,
      detail:
        "仅删除本地主机配置与命名会话定义，不会删除远端文件；已打开的会话将断开，应用不会自动重连。此操作不可撤销。",
      confirmLabel: "删除主机",
      danger: true,
    });
    if (!confirmed) return;
    try {
      await deleteHosts([[host.id, host.updatedAt]]);
      this.callbacks.onHostsRemoved([host.id]);
      await this.callbacks.onDataChanged();
      this.notify(`已删除主机“${address}”`);
    } catch (error) {
      this.notify(`删除失败：${describeHostSaveError(error)}`, "error");
    }
  }

  private async batchFavorite(): Promise<void> {
    if (this.selected.size === 0) return;
    const ids = [...this.selected];
    try {
      const preview = await batchHosts(ids, "favorite");
      const confirmed = await confirmAction({
        title: "批量收藏",
        message: preview,
        detail: "将为所选主机设置收藏标记（已收藏的保持不变）。",
        confirmLabel: "收藏所选",
      });
      if (!confirmed) return;
      const errors: string[] = [];
      for (const host of this.hosts.filter((entry) => this.selected.has(entry.id))) {
        if (host.favorite) continue;
        try {
          await setHostFavorite(host.id, true, host.updatedAt);
        } catch (error) {
          errors.push(`${displayHostAddress(host.address)}：${describeHostSaveError(error)}`);
        }
      }
      await this.callbacks.onDataChanged();
      if (errors.length > 0) this.notify(`部分收藏失败：${errors.join("；")}`, "error");
      else this.notify(`已收藏 ${ids.length} 台主机`);
    } catch (error) {
      this.notify(`批量收藏失败：${describeHostSaveError(error)}`, "error");
    }
  }

  private async batchDelete(): Promise<void> {
    if (this.selected.size === 0) return;
    const ids = [...this.selected];
    try {
      const preview = await batchHosts(ids, "delete");
      const confirmed = await confirmAction({
        title: "批量删除主机",
        message: preview,
        detail:
          "仅删除所选主机（显式勾选）的本地配置与会话定义，不会删除远端文件；相关活动会话将断开且不可撤销。",
        confirmLabel: "删除所选",
        danger: true,
      });
      if (!confirmed) return;
      const targets = selectionTargets(this.hosts, this.selected);
      await deleteHosts(targets);
      this.callbacks.onHostsRemoved(ids);
      this.selected.clear();
      await this.callbacks.onDataChanged();
      this.notify(`已删除 ${ids.length} 台主机`);
    } catch (error) {
      this.notify(`批量删除失败：${describeHostSaveError(error)}`, "error");
    }
  }
}

function statusTitle(status: SessionLiveStatus): string {
  switch (status) {
    case "connected":
      return "已连接";
    case "connecting":
      return "正在连接";
    case "authenticating":
      return "正在认证";
    case "failed":
      return "连接失败";
    case "disconnected":
      return "已断开";
    default:
      return "未连接";
  }
}

function cssEscape(value: string): string {
  return value.replace(/["\\]/g, "\\$&");
}

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[char] ?? char,
  );
}

function escapeAttr(value: string): string {
  return escapeHtml(value);
}
