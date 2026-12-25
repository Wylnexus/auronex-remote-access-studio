//! 集中式 SFTP IPC 封装（唯一允许 invoke 的 SFTP 位置）。

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface SftpEntry {
  name: string;
  kind: "dir" | "file" | "symlink" | "other";
  size: number | null;
  modifiedAt: number | null;
  permissions: string;
}

export interface SftpDirListing {
  currentPath: string;
  entries: SftpEntry[];
  stale: boolean;
}

export interface SftpTask {
  id: string;
  hostId: string;
  kind: "upload" | "download" | "mkdir" | "rename" | "delete";
  remotePath: string;
  localPath: string | null;
  newRemotePath: string | null;
  status: "queued" | "running" | "completed" | "failed" | "cancelled" | "interrupted" | "unknown" | "integrity_failed";
  transferred: number;
  total: number | null;
}

export interface SftpCommandError {
  code: string;
  message: string;
}

function normalize(value: unknown): SftpCommandError {
  if (typeof value === "object" && value !== null) {
    const raw = value as Record<string, unknown>;
    if (typeof raw.code === "string") {
      return { code: raw.code, message: typeof raw.message === "string" ? raw.message : "" };
    }
  }
  return { code: "unknown", message: String(value) };
}

export function sftpConnect(
  hostId: string,
  password: string,
  useSavedPassword = false,
): Promise<string> {
  return invoke<string>("sftp_connect", { hostId, password, useSavedPassword }).catch(normalizeErrorThrow);
}
export function sftpListDir(sessionId: string, path?: string, showHidden?: boolean): Promise<SftpDirListing> {
  return invoke<SftpDirListing>("sftp_list_dir", { sessionId, path: path ?? ".", showHidden: showHidden ?? false }).catch(normalizeErrorThrow);
}
export function sftpMkdir(sessionId: string, name: string): Promise<string> {
  return invoke<string>("sftp_mkdir", { sessionId, name }).catch(normalizeErrorThrow);
}
export async function sftpRename(sessionId: string, oldName: string, newName: string): Promise<void> {
  await invoke("sftp_rename", { sessionId, oldName, newName }).catch(normalizeErrorThrow);
}
export function sftpDelete(sessionId: string, name: string, isDir?: boolean): Promise<string> {
  return invoke<string>("sftp_delete", { sessionId, name, isDir: isDir ?? false }).catch(normalizeErrorThrow);
}
export function sftpUpload(sessionId: string, hostId: string, remotePath: string, localPath: string): Promise<string> {
  return invoke<string>("sftp_upload", { sessionId, hostId, remotePath, localPath }).catch(normalizeErrorThrow);
}
export function sftpDownload(sessionId: string, hostId: string, remotePath: string, localPath: string): Promise<string> {
  return invoke<string>("sftp_download", { sessionId, hostId, remotePath, localPath }).catch(normalizeErrorThrow);
}
export function sftpTasks(): Promise<SftpTask[]> {
  return invoke<SftpTask[]>("sftp_tasks").catch(normalizeErrorThrow);
}
export async function sftpCancelTask(taskId: string): Promise<void> {
  await invoke("sftp_cancel_task", { taskId }).catch(normalizeErrorThrow);
}
export function sftpStartNext(): Promise<string | null> {
  return invoke<string | null>("sftp_start_next").catch(normalizeErrorThrow);
}
/** 驱动队列执行真实传输；返回 true 表示执行了一个任务。 */
export function sftpPump(): Promise<boolean> {
  return invoke<boolean>("sftp_pump").catch(normalizeErrorThrow);
}
export function sftpPutFile(sessionId: string, remotePath: string, contentBase64: string): Promise<number> {
  return invoke<number>("sftp_put_file", { sessionId, remotePath, contentBase64 }).catch(normalizeErrorThrow);
}
export function sftpGetFile(sessionId: string, remotePath: string): Promise<string> {
  return invoke<string>("sftp_get_file", { sessionId, remotePath }).catch(normalizeErrorThrow);
}

function normalizeErrorThrow(value: unknown): never {
  throw normalize(value);
}

/** SFTP 进度/终态事件（sftp://event）。 */
export type SftpProgressEvent = {
  type?: "finished";
  taskId: string;
  transferred?: number;
  total?: number | null;
  percent?: number | null;
  status?: string;
};

/** 订阅 SFTP 事件；返回取消订阅函数。 */
export function listenSftpEvents(handler: (event: SftpProgressEvent) => void) {
  return listen<SftpProgressEvent>("sftp://event", (event) => handler(event.payload));
}
