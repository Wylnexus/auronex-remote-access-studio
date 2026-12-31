//! 工作区状态容器：包装纯函数状态与 localStorage 持久化，并向组件广播变更。
//! 仅维护展示/布局状态；连接与主机配置的权威来源仍是后端。

import {
  addHostSession,
  closeHostWorkspace,
  defaultWorkspace,
  loadWorkspace,
  openHost,
  openSession,
  pruneHosts,
  removeHostSession,
  renameHostSession,
  resetOpenWorkspaces as resetOpenWorkspacesState,
  saveWorkspace,
  setActiveHost,
  setActiveSession,
  setHostExpanded,
  setLeftCollapsed,
  setRightCollapsed,
  toggleGroupCollapsed,
  toggleHostExpanded,
  type HostSession,
  type WorkspaceState,
} from "./workspace";

type StorageLike = Pick<Storage, "getItem" | "setItem">;

export class WorkspaceStore {
  private state: WorkspaceState;
  private readonly listeners = new Set<(state: WorkspaceState) => void>();
  private readonly storage: StorageLike | null;

  constructor(storage?: StorageLike | null, validHostIds?: ReadonlySet<string>) {
    this.storage = storage === undefined ? safeLocalStorage() : storage;
    this.state = loadWorkspace(this.storage, validHostIds);
  }

  get(): WorkspaceState {
    return this.state;
  }

  subscribe(listener: (state: WorkspaceState) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private commit(next: WorkspaceState): void {
    if (next === this.state) return;
    this.state = next;
    saveWorkspace(this.storage, next);
    for (const listener of [...this.listeners]) listener(next);
  }

  openHost(hostId: string): void {
    this.commit(openHost(this.state, hostId));
  }

  openSession(hostId: string, sessionId: string): void {
    this.commit(openSession(this.state, hostId, sessionId));
  }

  addSession(hostId: string, name: string): HostSession {
    const result = addHostSession(this.state, hostId, name);
    this.commit(result.state);
    return result.session;
  }

  renameSession(hostId: string, sessionId: string, name: string): { ok: boolean; message?: string } {
    const result = renameHostSession(this.state, hostId, sessionId, name);
    if (!result.ok) return { ok: false, message: result.message };
    this.commit(result.state);
    return { ok: true };
  }

  removeSession(hostId: string, sessionId: string): void {
    this.commit(removeHostSession(this.state, hostId, sessionId));
  }

  closeHost(hostId: string): void {
    this.commit(closeHostWorkspace(this.state, hostId));
  }

  setActiveHost(hostId: string): void {
    this.commit(setActiveHost(this.state, hostId));
  }

  setActiveSession(hostId: string, sessionId: string): void {
    this.commit(setActiveSession(this.state, hostId, sessionId));
  }

  toggleHostExpanded(hostId: string): void {
    this.commit(toggleHostExpanded(this.state, hostId));
  }

  setHostExpanded(hostId: string, expanded: boolean): void {
    this.commit(setHostExpanded(this.state, hostId, expanded));
  }

  toggleGroupCollapsed(groupId: string): void {
    this.commit(toggleGroupCollapsed(this.state, groupId));
  }

  setLeftCollapsed(collapsed: boolean): void {
    this.commit(setLeftCollapsed(this.state, collapsed));
  }

  setRightCollapsed(collapsed: boolean): void {
    this.commit(setRightCollapsed(this.state, collapsed));
  }

  /** 主机列表刷新后清理失效引用（已删除主机的会话/标签）。 */
  prune(validHostIds: ReadonlySet<string>): void {
    this.commit(pruneHosts(this.state, validHostIds));
  }

  /** 启动时清空上次遗留的已打开主机标签，让应用从欢迎页开始（C35）。 */
  resetOpenWorkspaces(): void {
    this.commit(resetOpenWorkspacesState(this.state));
  }
}

function safeLocalStorage(): StorageLike | null {
  try {
    const candidate = globalThis.localStorage;
    if (
      candidate &&
      typeof candidate.getItem === "function" &&
      typeof candidate.setItem === "function"
    ) {
      return candidate;
    }
  } catch {
    /* 隐私模式/权限限制：降级为内存状态。 */
  }
  return null;
}

export { defaultWorkspace };
