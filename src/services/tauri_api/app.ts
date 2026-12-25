//! 集中式应用级 IPC 封装（阶段 9：恢复、备份、数据管理、关于、更新与外部链接）。
//!
//! 页面/组件不得直接调用 `invoke`/`listen`（PROJECT_STRUCTURE §4；
//! `src/tests/security_config.test.ts` 会扫描断言）。所有命令均在后端
//! 白名单中注册，前端只传入已校验参数；外部 URL 由后端再次按官方白名单
//! 校验后才交给系统浏览器。

import { invoke } from "@tauri-apps/api/core";

/** 应用元信息（关于页）。应用自身许可证为 Auronex Proprietary License 时 `licensePending` 为 false。 */
export interface AppInfo {
  name: string;
  version: string;
  license: string;
  licensePending: boolean;
  officialReleasePage: string;
  officialRepoUrl: string;
}

/** 上次运行未正常退出时保留的安全 marker 信息。 */
export interface AbnormalExitInfo {
  markerStartedAt: string;
  markerVersion: string;
  markerPid: number;
}

/** 上次退出时（异常退出或正常退出时仍在队列/传输中）未完成的 SFTP 传输（不自动续传，不完整文件保留）。 */
export interface UnfinishedTransfer {
  taskId: string;
  kind: "upload" | "download" | string;
  hostId: string;
  localPath: string | null;
  remotePath: string;
  status: "interrupted" | "unknown" | string;
  partialFile: boolean;
}

export interface DbStatus {
  available: boolean;
  failureCode: string | null;
}

/** 环境预检报告（RT-13-01/02/05~08 候选最低版本，见 OPEN_QUESTIONS Q-01）。 */
export interface EnvironmentReport {
  os: string;
  osVersion: string;
  arch: string;
  supported: boolean;
  reasonCode: string | null;
  reason: string | null;
  dataDirWritable: boolean;
  webview: string;
  minimumOs: string;
}

export interface StartupStatus {
  abnormalExit: AbnormalExitInfo | null;
  db: DbStatus;
  unfinishedTransfers: UnfinishedTransfer[];
  dataDir: string;
  logDir: string;
  backupDir: string;
  appVersion: string;
  environment: EnvironmentReport;
}

/** 本地错误日志视图：只含白名单字段行，截断时 `truncated` 为 true。 */
export interface LogView {
  lines: string[];
  truncated: boolean;
  totalBytes: number;
}

export interface DbInspection {
  exists: boolean;
  sizeBytes: number | null;
  integrity: "ok" | "corrupt" | "unreadable" | "missing" | string;
  detailCode: string | null;
}

export interface BackupEntry {
  name: string;
  sizeBytes: number;
  createdAt: string | null;
}

export interface RestoreOutcome {
  restoredHosts: number;
  preservedOriginal: string | null;
}

export interface DataRetentionPreview {
  dataDir: string;
  willDelete: string[];
  willKeep: string[];
  credentialNote: string;
}

export interface DeleteDataResult {
  deleted: string[];
  /** true 表示至少一类本地数据未能删除（如目录只读）；`deleted` 仅列实际删除项。 */
  incomplete: boolean;
}

/** 第三方组件许可证与通知文档（应用内查看；随安装包分发，跨平台一致）。 */
export interface ThirdPartyNotices {
  title: string;
  content: string;
}

/** 后端命令错误：稳定 code + 简短中文原因，无秘密/路径。 */
export interface AppCommandError {
  code: string;
  message: string;
}

/** 读取应用元信息（应用名、版本、许可证状态、官方发布页）。 */
export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

/** 读取启动恢复状态（异常退出、数据库可用性、未完成传输、环境预检）。 */
export function startupStatus(): Promise<StartupStatus> {
  return invoke<StartupStatus>("startup_status");
}

/** 读取本地错误日志（仅白名单字段行；只在错误/异常提示入口调用）。 */
export function inspectLogs(): Promise<LogView> {
  return invoke<LogView>("inspect_logs");
}

/** 清除本地错误日志；不删除主机配置、数据库或备份。调用前必须二次确认。 */
export function clearLogs(): Promise<number> {
  return invoke<number>("clear_logs");
}

/** 检查本地数据库文件（只读；不修改/重建/覆盖）。 */
export function recoveryInspectDb(): Promise<DbInspection> {
  return invoke<DbInspection>("recovery_inspect_db");
}

/** 重试打开数据库；成功后恢复业务命令。 */
export function recoveryRetry(): Promise<StartupStatus> {
  return invoke<StartupStatus>("recovery_retry");
}

/** 列出本地备份（仅主机白名单字段，无秘密）。 */
export function backupList(): Promise<BackupEntry[]> {
  return invoke<BackupEntry[]>("backup_list");
}

/** 创建新的本地备份。 */
export function backupCreate(): Promise<BackupEntry> {
  return invoke<BackupEntry>("backup_create");
}

/** 从指定备份恢复主机与分组；恢复前保留原数据库文件（pre-restore 副本）。 */
export function backupRestore(name: string): Promise<RestoreOutcome> {
  return invoke<RestoreOutcome>("backup_restore", { name });
}

/** 删除本地数据前的预览：将删除项、将保留项与 OS 凭据说明。 */
export function dataRetentionPreview(): Promise<DataRetentionPreview> {
  return invoke<DataRetentionPreview>("data_retention_preview");
}

/** 删除本地数据；`confirmation` 必须精确为 "删除本地数据"（二次确认）。 */
export function deleteLocalData(confirmation: string): Promise<DeleteDataResult> {
  return invoke<DeleteDataResult>("delete_local_data", { confirmation });
}

/** 在系统浏览器中打开官方链接；后端再次按官方 URL 白名单校验。 */
export function openExternalUrl(url: string): Promise<void> {
  return invoke<void>("open_external_url", { url });
}

/** 读取第三方组件许可证与通知全文（只读；内容较长，按需调用）。 */
export function thirdPartyNotices(): Promise<ThirdPartyNotices> {
  return invoke<ThirdPartyNotices>("third_party_notices");
}
