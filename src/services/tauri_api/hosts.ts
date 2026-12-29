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
  /** 是否已保存密码到本机加密文件或本次运行已记住（非秘密；用于 UI 提示与自动连接）。 */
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

export function listHosts(): Promise<HostView[]> {
  return invoke<HostView[]>("list_hosts");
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

/** 保存主机密码到本机加密文件（仅用户明确勾选时调用；不使用系统钥匙串）。 */
export function saveHostPassword(hostId: string, password: string): Promise<HostView> {
  return invoke<HostView>("save_host_password", { hostId, password });
}

/** 清除主机在本机加密文件中保存的密码。 */
export function deleteHostPassword(hostId: string): Promise<HostView> {
  return invoke<HostView>("delete_host_password", { hostId });
}

export function batchHosts(ids: string[], action: string): Promise<string> {
  return invoke<string>("batch_hosts", { ids, action });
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
