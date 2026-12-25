//! Centralized, typed IPC wrapper for host commands.
//! No component calls `invoke` directly; all commands are declared here so
//! the allowlist can be audited in one place (PROJECT_STRUCTURE §4/§5).

import { invoke } from "@tauri-apps/api/core";

export interface HostView {
  id: string;
  name: string;
  groupId: string | null;
  address: string;
  port: number;
  username: string;
  tagsJson: string;
  /** 是否已在系统钥匙串保存密码（非秘密，仅用于 UI 提示与自动连接）。 */
  hasSavedPassword: boolean;
  favorite: boolean;
  lastConnectedAt: number | null;
  updatedAt: number;
}

export interface HostInput {
  id: string;
  name: string;
  groupId: string | null;
  address: string;
  port: number;
  username: string;
  tagsJson: string;
  favorite: boolean;
}

export interface HostQuery {
  text?: string;
  groupId?: string | null;
  favoriteOnly?: boolean;
  sortField?: SortField;
  descending?: boolean;
}

export interface GroupView {
  id: string;
  name: string;
  updatedAt: number;
}

export type SortField =
  | "name"
  | "address"
  | "port"
  | "username"
  | "last_connected"
  | "favorite";

export const HOST_COMMANDS = [
  "list_hosts",
  "search_hosts",
  "create_host",
  "update_host",
  "set_host_favorite",
  "duplicate_host",
  "delete_hosts",
  "batch_hosts",
  "save_host_password",
  "delete_host_password",
] as const;

export const GROUP_COMMANDS = [
  "list_groups",
  "create_group",
  "rename_group",
  "delete_group",
] as const;

export function listHosts(): Promise<HostView[]> {
  return invoke<HostView[]>("list_hosts");
}

export function searchHosts(query: HostQuery): Promise<HostView[]> {
  return invoke<HostView[]>("search_hosts", {
    text: query.text ?? "",
    groupId: query.groupId ?? null,
    favoriteOnly: query.favoriteOnly ?? false,
    sortField: query.sortField ?? "name",
    descending: query.descending ?? false,
  });
}

export function createHost(input: HostInput): Promise<HostView> {
  return invoke<HostView>("create_host", { input });
}

export function updateHost(
  input: HostInput,
  expectedUpdatedAt: number,
): Promise<HostView> {
  return invoke<HostView>("update_host", { input, expectedUpdatedAt });
}

export function setHostFavorite(
  id: string,
  favorite: boolean,
  expectedUpdatedAt: number,
): Promise<HostView> {
  return invoke<HostView>("set_host_favorite", { id, favorite, expectedUpdatedAt });
}

export function duplicateHost(
  sourceId: string,
  newId: string,
  newName: string,
): Promise<HostView> {
  return invoke<HostView>("duplicate_host", { sourceId, newId, newName });
}

export function deleteHosts(targets: Array<[string, number]>): Promise<number> {
  return invoke<number>("delete_hosts", { targets });
}

export function batchHosts(ids: string[], action: string): Promise<string> {
  return invoke<string>("batch_hosts", { ids, action });
}

/** 保存主机密码到系统钥匙串（仅用户明确勾选时调用）；返回 hasSavedPassword=true 的主机。 */
export function saveHostPassword(hostId: string, password: string): Promise<HostView> {
  return invoke<HostView>("save_host_password", { hostId, password });
}

/** 清除主机在系统钥匙串中保存的密码；返回 hasSavedPassword=false 的主机。 */
export function deleteHostPassword(hostId: string): Promise<HostView> {
  return invoke<HostView>("delete_host_password", { hostId });
}

export function listGroups(): Promise<GroupView[]> {
  return invoke<GroupView[]>("list_groups");
}

export function createGroup(id: string, name: string): Promise<GroupView> {
  return invoke<GroupView>("create_group", { id, name });
}

export function renameGroup(
  id: string,
  name: string,
  expectedUpdatedAt: number,
): Promise<GroupView> {
  return invoke<GroupView>("rename_group", { id, name, expectedUpdatedAt });
}

export function deleteGroup(id: string, expectedUpdatedAt: number): Promise<number> {
  return invoke<number>("delete_group", { id, expectedUpdatedAt });
}
