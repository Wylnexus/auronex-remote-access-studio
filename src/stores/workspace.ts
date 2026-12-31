//! 工作区状态（前端展示/布局状态，纯逻辑、无 DOM、可单测）。
//!
//! 持久化到 `localStorage` 的内容仅包含：
//! - 每台主机下的命名会话（子标签）定义（id/名称；**不**包含任何凭据/连接参数）；
//! - 已打开的主机工作区标签、当前主机/当前会话；
//! - 左侧 IP 展开状态、分组折叠状态、左右面板折叠状态。
//!
//! 活动的 SSH 连接/终端内容不持久化（连接始终需要重新认证）；后端仍是连接
//! 状态与主机配置的权威来源。删除主机后由 `pruneHosts` 清理对应会话。

export interface HostSession {
  id: string;
  name: string;
}

export interface WorkspaceState {
  sessionsByHost: Record<string, HostSession[]>;
  openHosts: string[];
  activeHostId: string | null;
  activeSessionByHost: Record<string, string | null>;
  expandedHosts: string[];
  collapsedGroups: string[];
  leftCollapsed: boolean;
  rightCollapsed: boolean;
}

export const WORKSPACE_STORAGE_KEY = "auronex.workspace.v1";
export const MAX_SESSION_NAME_LEN = 64;
export const DEFAULT_SESSION_NAME = "标签";

export function defaultWorkspace(): WorkspaceState {
  return {
    sessionsByHost: {},
    openHosts: [],
    activeHostId: null,
    activeSessionByHost: {},
    expandedHosts: [],
    collapsedGroups: [],
    leftCollapsed: false,
    rightCollapsed: false,
  };
}

/** 生成会话 id（≤64 字符）；优先 Web Crypto。 */
export function makeSessionId(): string {
  const cryptoApi = (globalThis as { crypto?: { randomUUID?: () => string } }).crypto;
  if (cryptoApi && typeof cryptoApi.randomUUID === "function") {
    return `s-${cryptoApi.randomUUID()}`;
  }
  return `s-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

/** 校验/规范化会话名称：trim 后非空且 ≤64 字符；返回规范化名称或错误信息。 */
export function sanitizeSessionName(
  raw: string,
): { ok: true; name: string } | { ok: false; message: string } {
  const name = raw.replace(/[\u0000-\u001f\u007f]/g, "").trim();
  if (!name) return { ok: false, message: "会话名称不能为空" };
  if (name.length > MAX_SESSION_NAME_LEN) {
    return { ok: false, message: `会话名称不能超过 ${MAX_SESSION_NAME_LEN} 个字符` };
  }
  return { ok: true, name };
}

/** 生成下一个默认子标签名称：“标签1”“标签2”……（不复用已占用名称）。 */
export function nextSessionName(existing: readonly HostSession[]): string {
  const used = new Set(existing.map((session) => session.name));
  for (let index = 1; index < 10_000; index += 1) {
    const candidate = `${DEFAULT_SESSION_NAME}${index}`;
    if (!used.has(candidate)) return candidate;
  }
  return `${DEFAULT_SESSION_NAME}${Date.now()}`;
}

export function sessionKey(hostId: string, sessionId: string): string {
  return `${hostId}:${sessionId}`;
}

function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

/**
 * 从存储读取工作区并做结构/引用清洗。任何字段非法时回退默认值；
 * `validHostIds` 提供时只保留仍存在的主机（会话、打开标签、展开状态）。
 */
export function loadWorkspace(
  storage: Pick<Storage, "getItem"> | null,
  validHostIds?: ReadonlySet<string>,
): WorkspaceState {
  const base = defaultWorkspace();
  let raw: unknown = null;
  try {
    const text = storage?.getItem(WORKSPACE_STORAGE_KEY) ?? null;
    if (text) raw = JSON.parse(text);
  } catch {
    raw = null;
  }
  if (typeof raw !== "object" || raw === null) return base;
  const record = raw as Record<string, unknown>;

  const sessionsByHost: Record<string, HostSession[]> = {};
  const hostAllowed = (hostId: string): boolean => !validHostIds || validHostIds.has(hostId);
  if (typeof record.sessionsByHost === "object" && record.sessionsByHost !== null) {
    for (const [hostId, value] of Object.entries(
      record.sessionsByHost as Record<string, unknown>,
    )) {
      if (!hostAllowed(hostId)) continue;
      if (!Array.isArray(value)) continue;
      const sessions: HostSession[] = [];
      const seenIds = new Set<string>();
      const seenNames = new Set<string>();
      for (const item of value) {
        if (typeof item !== "object" || item === null) continue;
        const entry = item as Record<string, unknown>;
        if (typeof entry.id !== "string" || typeof entry.name !== "string") continue;
        const checked = sanitizeSessionName(entry.name);
        if (!checked.ok || seenIds.has(entry.id) || seenNames.has(checked.name)) continue;
        seenIds.add(entry.id);
        seenNames.add(checked.name);
        sessions.push({ id: entry.id, name: checked.name });
      }
      if (sessions.length > 0) sessionsByHost[hostId] = sessions;
    }
  }

  const valid = (hostId: string): boolean => !validHostIds || validHostIds.has(hostId);

  const openHosts = isStringArray(record.openHosts)
    ? [...new Set(record.openHosts)].filter((id) => valid(id) && Boolean(sessionsByHost[id]))
    : [];
  const activeHostIdRaw =
    typeof record.activeHostId === "string" && openHosts.includes(record.activeHostId)
      ? record.activeHostId
      : (openHosts[0] ?? null);
  const activeSessionByHost: Record<string, string | null> = {};
  if (typeof record.activeSessionByHost === "object" && record.activeSessionByHost !== null) {
    for (const [hostId, value] of Object.entries(
      record.activeSessionByHost as Record<string, unknown>,
    )) {
      if (typeof value !== "string") continue;
      const sessions = sessionsByHost[hostId] ?? [];
      if (sessions.some((session) => session.id === value)) activeSessionByHost[hostId] = value;
    }
  }
  if (activeHostIdRaw && !activeSessionByHost[activeHostIdRaw]) {
    activeSessionByHost[activeHostIdRaw] =
      sessionsByHost[activeHostIdRaw]?.[0]?.id ?? null;
  }
  const expandedHosts = isStringArray(record.expandedHosts)
    ? [...new Set(record.expandedHosts)].filter(
        (id) => valid(id) && Boolean(sessionsByHost[id]),
      )
    : [];
  const collapsedGroups = isStringArray(record.collapsedGroups)
    ? [...new Set(record.collapsedGroups)]
    : [];

  return {
    sessionsByHost,
    openHosts,
    activeHostId: activeHostIdRaw,
    activeSessionByHost,
    expandedHosts,
    collapsedGroups,
    leftCollapsed: record.leftCollapsed === true,
    rightCollapsed: record.rightCollapsed === true,
  };
}

export function saveWorkspace(
  storage: Pick<Storage, "setItem"> | null,
  state: WorkspaceState,
): void {
  try {
    storage?.setItem(WORKSPACE_STORAGE_KEY, JSON.stringify(state));
  } catch {
    // 存储不可用时静默降级为内存状态（不影响使用）。
  }
}

/** 打开主机工作区：加入主机标签、设为当前主机；优先恢复上次会话，否则第一个会话。 */
export function openHost(state: WorkspaceState, hostId: string): WorkspaceState {
  const sessions = state.sessionsByHost[hostId] ?? [];
  const openHosts = state.openHosts.includes(hostId)
    ? state.openHosts
    : [...state.openHosts, hostId];
  const remembered = state.activeSessionByHost[hostId] ?? null;
  const activeSession =
    remembered && sessions.some((session) => session.id === remembered)
      ? remembered
      : (sessions[0]?.id ?? null);
  return {
    ...state,
    openHosts,
    activeHostId: hostId,
    activeSessionByHost: { ...state.activeSessionByHost, [hostId]: activeSession },
    expandedHosts: state.expandedHosts.includes(hostId)
      ? state.expandedHosts
      : [...state.expandedHosts, hostId],
  };
}

/** 打开主机并定位到指定会话（用于左侧树/主机标签点击）。 */
export function openSession(
  state: WorkspaceState,
  hostId: string,
  sessionId: string,
): WorkspaceState {
  const opened = openHost(state, hostId);
  const sessions = opened.sessionsByHost[hostId] ?? [];
  if (!sessions.some((session) => session.id === sessionId)) {
    return opened;
  }
  return {
    ...opened,
    activeSessionByHost: { ...opened.activeSessionByHost, [hostId]: sessionId },
    expandedHosts: opened.expandedHosts.includes(hostId)
      ? opened.expandedHosts
      : [...opened.expandedHosts, hostId],
  };
}

/** 在主机下新增命名会话，打开该主机并设为当前会话。 */
export function addHostSession(
  state: WorkspaceState,
  hostId: string,
  name: string,
  id: string = makeSessionId(),
): { state: WorkspaceState; session: HostSession } {
  const session: HostSession = { id, name };
  const existing = state.sessionsByHost[hostId] ?? [];
  const opened = openHost(state, hostId);
  return {
    session,
    state: {
      ...opened,
      sessionsByHost: { ...opened.sessionsByHost, [hostId]: [...existing, session] },
      activeHostId: hostId,
      activeSessionByHost: { ...opened.activeSessionByHost, [hostId]: id },
      expandedHosts: opened.expandedHosts.includes(hostId)
        ? opened.expandedHosts
        : [...opened.expandedHosts, hostId],
    },
  };
}

/** 重命名会话（同主机内不允许重名；空/超长拒绝）。 */
export function renameHostSession(
  state: WorkspaceState,
  hostId: string,
  sessionId: string,
  rawName: string,
): { ok: true; state: WorkspaceState; name: string } | { ok: false; message: string } {
  const checked = sanitizeSessionName(rawName);
  if (!checked.ok) return checked;
  const sessions = state.sessionsByHost[hostId] ?? [];
  const target = sessions.find((session) => session.id === sessionId);
  if (!target) return { ok: false, message: "会话不存在或已被删除" };
  if (
    sessions.some((session) => session.id !== sessionId && session.name === checked.name)
  ) {
    return { ok: false, message: "同一主机下已存在同名会话" };
  }
  return {
    ok: true,
    name: checked.name,
    state: {
      ...state,
      sessionsByHost: {
        ...state.sessionsByHost,
        [hostId]: sessions.map((session) =>
          session.id === sessionId ? { ...session, name: checked.name } : session,
        ),
      },
    },
  };
}

/** 删除会话定义；若删除的是当前会话，优先切到相邻会话。 */
export function removeHostSession(
  state: WorkspaceState,
  hostId: string,
  sessionId: string,
): WorkspaceState {
  const sessions = state.sessionsByHost[hostId] ?? [];
  const index = sessions.findIndex((session) => session.id === sessionId);
  if (index < 0) return state;
  const remaining = sessions.filter((session) => session.id !== sessionId);
  const sessionsByHost = { ...state.sessionsByHost };
  if (remaining.length > 0) sessionsByHost[hostId] = remaining;
  else delete sessionsByHost[hostId];

  const activeSession = state.activeSessionByHost[hostId] ?? null;
  let nextActive = activeSession;
  if (activeSession === sessionId) {
    nextActive = remaining[Math.min(index, remaining.length - 1)]?.id ?? null;
  }
  const activeSessionByHost = { ...state.activeSessionByHost, [hostId]: nextActive };
  const expandedHosts = remaining.length === 0
    ? state.expandedHosts.filter((id) => id !== hostId)
    : state.expandedHosts;
  return {
    ...state,
    sessionsByHost,
    activeSessionByHost,
    expandedHosts,
  };
}

/** 关闭主机工作区标签（保留该主机会话定义，左侧树仍可见；不删除数据）。 */
export function closeHostWorkspace(state: WorkspaceState, hostId: string): WorkspaceState {
  if (!state.openHosts.includes(hostId)) return state;
  const index = state.openHosts.indexOf(hostId);
  const openHosts = state.openHosts.filter((id) => id !== hostId);
  if (state.activeHostId !== hostId) return { ...state, openHosts };
  const nextHost = openHosts[Math.min(index, openHosts.length - 1)] ?? null;
  const nextSession = nextHost
    ? (state.activeSessionByHost[nextHost] ??
        state.sessionsByHost[nextHost]?.[0]?.id ??
        null)
    : null;
  return {
    ...state,
    openHosts,
    activeHostId: nextHost,
    activeSessionByHost: nextHost
      ? { ...state.activeSessionByHost, [nextHost]: nextSession }
      : state.activeSessionByHost,
  };
}

export function setActiveHost(state: WorkspaceState, hostId: string): WorkspaceState {
  return openHost(state, hostId);
}

export function setActiveSession(
  state: WorkspaceState,
  hostId: string,
  sessionId: string,
): WorkspaceState {
  return openSession(state, hostId, sessionId);
}

export function toggleHostExpanded(state: WorkspaceState, hostId: string): WorkspaceState {
  const expanded = state.expandedHosts.includes(hostId);
  return {
    ...state,
    expandedHosts: expanded
      ? state.expandedHosts.filter((id) => id !== hostId)
      : [...state.expandedHosts, hostId],
  };
}

export function setHostExpanded(
  state: WorkspaceState,
  hostId: string,
  expanded: boolean,
): WorkspaceState {
  const has = state.expandedHosts.includes(hostId);
  if (has === expanded) return state;
  return {
    ...state,
    expandedHosts: expanded
      ? [...state.expandedHosts, hostId]
      : state.expandedHosts.filter((id) => id !== hostId),
  };
}

export function toggleGroupCollapsed(state: WorkspaceState, groupId: string): WorkspaceState {
  const collapsed = state.collapsedGroups.includes(groupId);
  return {
    ...state,
    collapsedGroups: collapsed
      ? state.collapsedGroups.filter((id) => id !== groupId)
      : [...state.collapsedGroups, groupId],
  };
}

export function setLeftCollapsed(state: WorkspaceState, collapsed: boolean): WorkspaceState {
  return state.leftCollapsed === collapsed ? state : { ...state, leftCollapsed: collapsed };
}

export function setRightCollapsed(state: WorkspaceState, collapsed: boolean): WorkspaceState {
  return state.rightCollapsed === collapsed ? state : { ...state, rightCollapsed: collapsed };
}

/**
 * 启动时清理上次遗留的“已打开主机工作区标签”（C35）：
 * 清空 openHosts / activeHostId / activeSessionByHost，使应用每次启动都落在欢迎页，
 * 不显示任何服务器 IP 标签。主机配置与每台主机的会话定义（sessionsByHost）保留，
 * 左侧树的展开/分组折叠与左右栏折叠状态也不受影响。
 */
export function resetOpenWorkspaces(state: WorkspaceState): WorkspaceState {
  if (
    state.openHosts.length === 0 &&
    state.activeHostId === null &&
    Object.keys(state.activeSessionByHost).length === 0
  ) {
    return state;
  }
  return { ...state, openHosts: [], activeHostId: null, activeSessionByHost: {} };
}

/** 清理已删除主机的会话/打开标签/展开状态；修正当前主机/会话引用。 */
export function pruneHosts(
  state: WorkspaceState,
  validHostIds: ReadonlySet<string>,
): WorkspaceState {
  const sessionsByHost: Record<string, HostSession[]> = {};
  for (const [hostId, sessions] of Object.entries(state.sessionsByHost)) {
    if (validHostIds.has(hostId) && sessions.length > 0) sessionsByHost[hostId] = sessions;
  }
  const openHosts = state.openHosts.filter((id) => validHostIds.has(id) && sessionsByHost[id]);
  const activeHostId =
    state.activeHostId && openHosts.includes(state.activeHostId)
      ? state.activeHostId
      : (openHosts[0] ?? null);
  const activeSessionByHost: Record<string, string | null> = {};
  for (const hostId of openHosts) {
    const sessions = sessionsByHost[hostId] ?? [];
    const remembered = state.activeSessionByHost[hostId] ?? null;
    activeSessionByHost[hostId] =
      remembered && sessions.some((session) => session.id === remembered)
        ? remembered
        : (sessions[0]?.id ?? null);
  }
  return {
    ...state,
    sessionsByHost,
    openHosts,
    activeHostId,
    activeSessionByHost,
    expandedHosts: state.expandedHosts.filter((id) => validHostIds.has(id)),
  };
}
