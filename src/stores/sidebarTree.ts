//! 左侧主机导航树的纯数据构建（分组 / 收藏 / 搜索 / 排序），无 DOM、可单测。
//!
//! 规则：
//! - 收藏主机固定在“收藏”分组（不重复出现在原分组）；其余按所属分组展示，
//!   未知分组或 `groupId=null` 的主机归入末尾“未分组”。
//! - 搜索匹配名称、地址、用户名、标签（JSON 数组文本）、端口；空格分隔的多个
//!   关键词需全部命中（不区分大小写）。
//! - 排序支持名称/地址/端口/用户名/最近连接/收藏，降序由 `descending` 控制；
//!   相同值按 id 稳定排序，保证刷新后顺序稳定。
//! - 分组按名称稳定排序；空分组保留（便于“+ 新建主机到此分组”）。

import type { GroupView, HostView, SortField } from "../services/tauri_api/hosts";

export interface SidebarFilters {
  text: string;
  sortField: SortField;
  descending: boolean;
  favoritesOnly: boolean;
}

export const DEFAULT_SIDEBAR_FILTERS: SidebarFilters = {
  text: "",
  sortField: "address",
  descending: false,
  favoritesOnly: false,
};

export type SidebarSectionKind = "favorites" | "group" | "ungrouped";

export interface SidebarSection {
  key: string;
  title: string;
  kind: SidebarSectionKind;
  /** 分组 id；收藏/未分组为 null。 */
  groupId: string | null;
  /** 分组更新时间（用于重命名/删除分组时的乐观锁）；收藏/未分组为 null。 */
  groupUpdatedAt: number | null;
  hosts: HostView[];
}

function tagsText(tagsJson: string): string {
  try {
    const parsed: unknown = JSON.parse(tagsJson);
    if (Array.isArray(parsed)) {
      return parsed.filter((item): item is string => typeof item === "string").join(" ");
    }
  } catch {
    // 旧式非 JSON 标签按原文参与搜索，不丢失。
  }
  return tagsJson;
}

/** 主机的可搜索文本（小写、空格连接）。 */
export function hostHaystack(host: HostView): string {
  return [
    host.name,
    host.address,
    host.username,
    String(host.port),
    tagsText(host.tagsJson),
  ]
    .join(" ")
    .toLowerCase();
}

/** 搜索匹配：按空白拆分关键词，全部命中才算匹配；空查询匹配全部。 */
export function hostMatchesText(host: HostView, text: string): boolean {
  const tokens = text
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean);
  if (tokens.length === 0) return true;
  const haystack = hostHaystack(host);
  return tokens.every((token) => haystack.includes(token));
}

function comparePrimitive(a: string | number, b: string | number): number {
  if (typeof a === "number" && typeof b === "number") return a - b;
  return String(a).localeCompare(String(b), "zh-CN", { numeric: true, sensitivity: "base" });
}

/** 比较两台主机；`descending=true` 时反转字段比较，但仍以 id 升序作最终稳定 tiebreak。 */
export function compareHosts(
  a: HostView,
  b: HostView,
  field: SortField,
  descending: boolean,
): number {
  let primary = 0;
  switch (field) {
    case "name":
      primary = comparePrimitive(a.name, b.name);
      break;
    case "address":
      primary = comparePrimitive(a.address, b.address);
      break;
    case "port":
      primary = a.port - b.port;
      break;
    case "username":
      primary = comparePrimitive(a.username, b.username);
      break;
    case "last_connected":
      primary = (a.lastConnectedAt ?? -1) - (b.lastConnectedAt ?? -1);
      break;
    case "favorite":
      primary = Number(a.favorite) - Number(b.favorite);
      break;
    default:
      primary = 0;
  }
  if (primary !== 0) return descending ? -primary : primary;
  return a.id.localeCompare(b.id);
}

function sortHosts(hosts: HostView[], filters: SidebarFilters): HostView[] {
  return [...hosts].sort((a, b) =>
    compareHosts(a, b, filters.sortField, filters.descending),
  );
}

/**
 * 构建左侧树分组：
 * 1. 收藏（favorite=true 且匹配搜索/筛选）；
 * 2. 各分组（非收藏主机；分组按名称排序，空分组保留）；
 * 3. 未分组（非收藏且 groupId 为空/指向不存在的分组）。
 */
export function buildSidebarTree(
  hosts: readonly HostView[],
  groups: readonly GroupView[],
  filters: SidebarFilters,
): SidebarSection[] {
  const matched = hosts.filter(
    (host) =>
      hostMatchesText(host, filters.text) && (!filters.favoritesOnly || host.favorite),
  );
  const sections: SidebarSection[] = [];

  const favorites = matched.filter((host) => host.favorite);
  if (favorites.length > 0) {
    sections.push({
      key: "__favorites__",
      title: "收藏",
      kind: "favorites",
      groupId: null,
      groupUpdatedAt: null,
      hosts: sortHosts(favorites, filters),
    });
  }
  if (filters.favoritesOnly) return sections;

  const sortedGroups = [...groups].sort((a, b) => {
    const byName = a.name.localeCompare(b.name, "zh-CN", { numeric: true, sensitivity: "base" });
    return byName !== 0 ? byName : a.id.localeCompare(b.id);
  });
  const knownGroupIds = new Set(sortedGroups.map((group) => group.id));
  const nonFavorite = matched.filter((host) => !host.favorite);

  for (const group of sortedGroups) {
    sections.push({
      key: `group:${group.id}`,
      title: group.name,
      kind: "group",
      groupId: group.id,
      groupUpdatedAt: group.updatedAt,
      hosts: sortHosts(
        nonFavorite.filter((host) => host.groupId === group.id),
        filters,
      ),
    });
  }

  const ungrouped = nonFavorite.filter(
    (host) => !host.groupId || !knownGroupIds.has(host.groupId),
  );
  if (ungrouped.length > 0) {
    sections.push({
      key: "__ungrouped__",
      title: "未分组",
      kind: "ungrouped",
      groupId: null,
      groupUpdatedAt: null,
      hosts: sortHosts(ungrouped, filters),
    });
  }
  return sections;
}

/** 主机地址展示：IPv6 用方括号包裹，IPv4/主机名原样（用于标题/终端标签）。 */
export function displayHostAddress(address: string): string {
  const trimmed = address.trim();
  if (trimmed.includes(":") && !trimmed.startsWith("[")) return `[${trimmed}]`;
  return trimmed;
}

/** 主机行副标题：名称与地址不同时显示名称，否则显示 `用户名@地址`（紧凑提示）。 */
export function hostSubtitle(host: HostView): string {
  if (host.name && host.name !== host.address) return host.name;
  return `${host.username}@${displayHostAddress(host.address)}`;
}
