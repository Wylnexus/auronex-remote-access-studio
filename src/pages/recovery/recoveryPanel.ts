//! 启动恢复面板（PRD §11 / RT-11-14、RT-11-15、RT-11-16、RT-11-20）。
//!
//! 渲染条件（任一满足）：上次异常退出、数据库不可用、存在未完成 SFTP 传输。
//! - 异常退出：展示 marker 记录时间/版本/进程号，明确 SSH 不恢复、未完成 SFTP
//!   标记为中断且不完整文件保留、不自动清理/续传；提供“查看本地错误日志”
//!   “清除日志”（确认后仅清日志，不删主机/数据库）与“关闭提示”。
//! - 未完成传输：逐项展示类型、状态（interrupted → 已中断 / unknown → 结果未知）、
//!   远端路径与本地路径（完整显示，不截断）；`.auronex-part` 保留时注明。
//! - 数据库不可用：failureCode 映射中文原因；提供“检查数据库”“从备份恢复”
//!   （先选择备份并确认，原文件保留为 pre-restore 副本）“重试”“查看本地错误日志”；
//!   恢复成功后先提示“数据库已恢复，正在重新加载”，再回调 `onDatabaseRecovered`。
//! - 本模块不直接使用 invoke/listen；所有 IPC 经 `services/tauri_api/app.ts`。
//! - 可访问性：结果区 `role="status"`/`aria-live`；状态同时用文字表达，不依赖颜色。

import {
  backupList,
  backupRestore,
  clearLogs,
  recoveryInspectDb,
  recoveryRetry,
  type AbnormalExitInfo,
  type BackupEntry,
  type DbInspection,
  type StartupStatus,
  type UnfinishedTransfer,
} from "../../services/tauri_api/app";
import { openLogViewer } from "./logViewer";
import {
  describeAppError,
  el,
  errorCodeOf,
  formatBytes,
  openModal,
  showToast,
  type ModalHandle,
} from "./ui";

/** 数据库 failureCode → 中文原因（未知 code 有兜底，不显示空白）。 */
export const DB_FAILURE_REASONS: Readonly<Record<string, string>> = {
  database_corrupt: "本地数据库疑似损坏，原文件已保留，未被覆盖",
  database_too_new: "数据库由更新版本创建，已阻止写入",
  database_busy: "数据库被占用",
  database_io: "无法访问数据库文件（检查数据目录权限）",
  unknown: "无法打开本地数据库",
};

export function describeDbFailure(code: string | null | undefined): string {
  if (!code) return DB_FAILURE_REASONS.unknown;
  return DB_FAILURE_REASONS[code] ?? `无法打开本地数据库（${code}）`;
}

/** 未完成传输类型的中文名；未知类型原样显示，不伪装为成功。 */
export function describeTransferKind(kind: string): string {
  switch (kind) {
    case "upload":
      return "上传";
    case "download":
      return "下载";
    default:
      return kind && kind.trim().length > 0 ? `未知类型（${kind}）` : "未知类型";
  }
}

/** 未完成传输状态：interrupted → 已中断；unknown → 结果未知；其它 → 未完成（不显示为成功）。 */
export function describeTransferStatus(status: string): string {
  switch (status) {
    case "interrupted":
      return "已中断";
    case "unknown":
      return "结果未知";
    default:
      return status && status.trim().length > 0 ? `未完成（${status}）` : "未完成";
  }
}

/** 备份下拉项文案：名称（时间，大小）。 */
export function backupOptionLabel(entry: BackupEntry): string {
  const time = entry.createdAt && entry.createdAt.trim().length > 0 ? entry.createdAt.trim() : "时间未知";
  return `${entry.name}（${time}，${formatBytes(entry.sizeBytes)}）`;
}

export interface DbInspectionSummary {
  /** 简短状态标签（文字表达，不依赖颜色）。 */
  statusLabel: string;
  /** 完整说明：结论 + 原文件是否保留 + 文件大小。 */
  description: string;
}

/** 把 `recoveryInspectDb()` 结果映射为可读文案；只读检查，不暗示自动修复。 */
export function describeDbInspection(result: DbInspection): DbInspectionSummary {
  const size =
    result.sizeBytes !== null && result.sizeBytes !== undefined
      ? `文件大小：${formatBytes(result.sizeBytes)}。`
      : "";
  switch (result.integrity) {
    case "ok":
      return {
        statusLabel: "完整性检查通过",
        description: `数据库文件完整性检查通过（ok）；${result.exists ? "文件存在" : "未检测到文件"}，${size || "未获取到文件大小。"}未修改文件。`,
      };
    case "corrupt":
      return {
        statusLabel: "疑似损坏",
        description: `完整性检查失败（corrupt）：数据库文件疑似损坏；原文件已保留，未被覆盖。${size}`,
      };
    case "unreadable":
      return {
        statusLabel: "无法读取",
        description: `数据库文件暂时无法读取（unreadable）：可能被占用、权限不足或 WAL 日志尚未合并；文件未被修改。${size}`,
      };
    case "missing":
      return {
        statusLabel: "文件缺失",
        description: "未找到数据库文件（missing）；应用不会自动重建或覆盖原数据。",
      };
    default:
      return {
        statusLabel: "检查完成",
        description: `检查结果：${result.integrity || "未知"}。${size}`,
      };
  }
}

export interface RecoveryPanelDeps {
  /** 数据库恢复成功后的回调（由应用入口重新读取启动状态并刷新界面）。 */
  onDatabaseRecovered: () => Promise<void> | void;
}

export class RecoveryPanel {
  private readonly root: HTMLElement;
  private readonly deps: RecoveryPanelDeps;
  private startup: StartupStatus | null = null;
  private statusEl: HTMLElement | null = null;
  private activeModal: ModalHandle | null = null;
  private disposed = false;

  constructor(root: HTMLElement, deps: RecoveryPanelDeps) {
    this.root = root;
    this.deps = deps;
  }

  async init(startup: StartupStatus): Promise<void> {
    if (this.disposed) return;
    this.startup = startup;
    this.closeActiveModal();
    this.statusEl = null;

    const abnormal = startup.abnormalExit ?? null;
    const transfers = Array.isArray(startup.unfinishedTransfers) ? startup.unfinishedTransfers : [];
    const dbUnavailable = !startup.db.available;

    if (abnormal === null && !dbUnavailable && transfers.length === 0) {
      this.root.innerHTML = "";
      return;
    }
    this.render(abnormal, transfers, dbUnavailable, startup);
  }

  /** 解除事件/关闭弹窗并清空面板；之后异步回调不再触碰 DOM。 */
  dispose(): void {
    this.disposed = true;
    this.closeActiveModal();
    this.statusEl = null;
    this.startup = null;
    this.root.innerHTML = "";
  }

  // ---------------------------------------------------------------- 渲染

  private render(
    abnormal: AbnormalExitInfo | null,
    transfers: UnfinishedTransfer[],
    dbUnavailable: boolean,
    startup: StartupStatus,
  ): void {
    const root = this.root;
    root.innerHTML = "";

    const section = el("section", "recovery-panel");
    section.setAttribute("aria-labelledby", "recovery-title");
    const title = el("h2", "recovery-title", "启动恢复");
    title.id = "recovery-title";
    // 文案按实际检测结果区分：异常退出 / 数据库不可用 / 仅上次退出时有未完成传输
    // （正常退出时仍在进行的传输也会保留并提示，但不误归因为"异常退出"，
    // 见 RT-11-14/15 与 M2 复验整改）。
    const introText =
      abnormal !== null
        ? "检测到上次运行未正常结束。应用不会自动恢复 SSH 会话、不会自动重建或覆盖任何数据；请查看以下信息并按需处理。"
        : dbUnavailable
          ? "本地数据库暂不可用。应用不会自动重建、覆盖或恢复任何数据；请查看以下信息并按需处理。"
          : "检测到上次退出时仍有未完成的 SFTP 传输。应用不会自动续传或清理不完整文件；请查看以下信息并按需处理。";
    section.append(
      title,
      el("p", "recovery-intro", introText),
    );

    if (abnormal !== null) section.append(this.renderAbnormal(abnormal));
    if (transfers.length > 0) section.append(this.renderTransfers(transfers));
    if (dbUnavailable) section.append(this.renderDatabase(startup));

    const status = el("p", "recovery-status");
    status.id = "recovery-status";
    status.setAttribute("role", "status");
    status.setAttribute("aria-live", "polite");
    section.append(status);
    this.statusEl = status;

    root.append(section);
  }

  private renderAbnormal(abnormal: AbnormalExitInfo): HTMLElement {
    const box = el("section", "recovery-section recovery-abnormal");
    box.setAttribute("aria-labelledby", "recovery-abnormal-title");
    const heading = el("h3", undefined, "上次未正常退出");
    heading.id = "recovery-abnormal-title";

    const startedAt = abnormal.markerStartedAt?.trim() || "未知时间";
    const version = abnormal.markerVersion?.trim() || "未知版本";
    const pid = abnormal.markerPid > 0 ? String(abnormal.markerPid) : "未知";
    const detail = el(
      "p",
      "recovery-abnormal-detail",
      `上次运行未正常退出（记录时间：${startedAt}；上次运行版本：${version}；进程号：${pid}）。`,
    );
    const explanation = el(
      "p",
      undefined,
      "SSH 会话不会恢复；未完成的 SFTP 任务标记为中断或结果未知，不完整文件（.auronex-part）会保留，不会自动清理、续传或重试。",
    );

    const actions = el("div", "recovery-actions");
    const viewLogs = this.button("查看本地错误日志", "recovery-view-logs");
    viewLogs.addEventListener("click", () => {
      void openLogViewer();
    });
    const clear = this.button("清除日志", "recovery-clear-logs");
    clear.addEventListener("click", () => {
      void this.clearLocalLogs();
    });
    const dismiss = this.button("关闭提示", "recovery-dismiss-abnormal", "secondary");
    dismiss.addEventListener("click", () => {
      box.hidden = true;
      this.announce("已关闭异常退出提示；未完成传输与数据库信息仍保留在下方。");
    });
    actions.append(viewLogs, clear, dismiss);

    box.append(heading, detail, explanation, actions);
    return box;
  }

  private renderTransfers(transfers: UnfinishedTransfer[]): HTMLElement {
    const box = el("section", "recovery-section recovery-transfers");
    box.setAttribute("aria-labelledby", "recovery-transfers-title");
    const heading = el("h3", undefined, `未完成的 SFTP 传输（${transfers.length} 项）`);
    heading.id = "recovery-transfers-title";
    const exitContext = this.startup?.abnormalExit != null ? "异常退出时" : "上次退出时";
    box.append(
      heading,
      el(
        "p",
        undefined,
        `以下任务在${exitContext}尚未完成，状态为“已中断”或“结果未知”，不会自动重试或续传；如保留了不完整文件会在下方注明。`,
      ),
    );

    const list = el("ul", "recovery-transfer-list");
    for (const transfer of transfers) {
      list.append(this.renderTransferItem(transfer));
    }
    box.append(list);
    return box;
  }

  private renderTransferItem(transfer: UnfinishedTransfer): HTMLElement {
    const item = el("li", "recovery-transfer");
    const statusTone =
      transfer.status === "interrupted" ? "interrupted" : transfer.status === "unknown" ? "unknown" : "unfinished";
    const head = el("div", "recovery-transfer-head");
    head.append(
      el("span", "transfer-kind", `类型：${describeTransferKind(transfer.kind)}`),
      el("span", `status-badge status-${statusTone}`, `状态：${describeTransferStatus(transfer.status)}`),
    );
    item.append(head);

    const remoteRow = el("p", "path-row");
    remoteRow.append(
      el("span", "path-label", "远端路径："),
      el("code", "full-path", transfer.remotePath?.trim() || "（未记录）"),
    );
    item.append(remoteRow);

    const localRow = el("p", "path-row");
    const localPath = transfer.localPath && transfer.localPath.length > 0 ? transfer.localPath : "";
    localRow.append(
      el("span", "path-label", "本地路径："),
      el("code", "full-path", localPath || "（未记录本地路径）"),
    );
    item.append(localRow);

    if (transfer.partialFile) {
      item.append(
        el(
          "p",
          "partial-note",
          "不完整文件已保留（.auronex-part），不会自动清理或续传；请确认后再自行处理。",
        ),
      );
    }
    if (transfer.kind === "upload") {
      item.append(
        el(
          "p",
          "partial-note",
          "上传中断时远端可能残留 .auronex-part 临时文件；不会自动清理或续传，请在远端确认后自行处理。",
        ),
      );
    }
    return item;
  }

  private renderDatabase(startup: StartupStatus): HTMLElement {
    const box = el("section", "recovery-section recovery-db");
    box.setAttribute("aria-labelledby", "recovery-db-title");
    const heading = el("h3", undefined, "本地数据库不可用");
    heading.id = "recovery-db-title";

    const reason = el("p", "db-failure-reason", describeDbFailure(startup.db.failureCode));
    reason.id = "recovery-db-reason";
    const explanation = el(
      "p",
      undefined,
      "应用已保留原始数据库文件，不会自动重建或覆盖。主机与分组功能在数据库恢复前暂不可用；你可以检查数据库、从备份恢复、重试打开或查看本地错误日志。",
    );

    const actions = el("div", "recovery-actions");
    const inspect = this.button("检查数据库", "recovery-inspect-db");
    const restore = this.button("从备份恢复", "recovery-restore-db");
    const retry = this.button("重试", "recovery-retry-db");
    const viewLogs = this.button("查看本地错误日志", "recovery-db-logs");
    viewLogs.addEventListener("click", () => {
      void openLogViewer();
    });

    const result = el("div", "recovery-db-result");
    result.id = "recovery-db-result";
    result.setAttribute("role", "status");
    result.setAttribute("aria-live", "polite");

    inspect.addEventListener("click", () => {
      void this.inspectDatabase(inspect, result);
    });
    restore.addEventListener("click", () => {
      void this.prepareRestore(restore);
    });
    retry.addEventListener("click", () => {
      void this.retryDatabase(retry, reason);
    });

    actions.append(inspect, restore, retry, viewLogs);
    box.append(heading, reason, explanation, actions, result);
    return box;
  }

  // ---------------------------------------------------------------- 行为

  private async clearLocalLogs(): Promise<void> {
    const confirmed = window.confirm(
      "确认清除本地错误日志？此操作只清除本地日志，不会删除主机配置、数据库或备份，且不可恢复。",
    );
    if (!confirmed) {
      this.announce("已取消清除日志；本地日志保持不变。");
      return;
    }
    try {
      const removed = await clearLogs();
      this.announce(
        removed > 0
          ? `已清除本地日志（${removed} 个文件）；主机配置、数据库与备份未受影响。`
          : "没有需要清除的本地日志文件。",
      );
    } catch (value) {
      this.announce(`清除日志失败：${describeAppError(value, "请稍后重试")}`);
    }
  }

  private async inspectDatabase(
    button: HTMLButtonElement,
    result: HTMLElement,
  ): Promise<void> {
    button.disabled = true;
    result.replaceChildren(el("p", "recovery-result", "正在检查数据库（只读，不修改文件）…"));
    try {
      const inspection = await recoveryInspectDb();
      if (this.disposed) return;
      const summary = describeDbInspection(inspection);
      const detail = inspection.detailCode ? `（详情代码：${inspection.detailCode}）` : "";
      const line = el(
        "p",
        `recovery-result recovery-result-${inspection.integrity}`,
        `${summary.statusLabel}：${summary.description}${detail}`,
      );
      result.replaceChildren(line);
      this.announce("数据库检查完成；原始数据库文件未被修改。");
    } catch (value) {
      if (this.disposed) return;
      result.replaceChildren(
        el("p", "recovery-result recovery-result-error", `检查失败：${describeAppError(value, "无法检查数据库，请稍后重试")}`),
      );
      this.announce("数据库检查失败；原始数据库文件未被修改。");
    } finally {
      if (!this.disposed) button.disabled = false;
    }
  }

  private async retryDatabase(button: HTMLButtonElement, reason: HTMLElement): Promise<void> {
    button.disabled = true;
    this.announce("正在重试打开本地数据库…");
    try {
      const next = await recoveryRetry();
      if (this.disposed) return;
      this.startup = next;
      await this.notifyRecovered("数据库已恢复，正在重新加载…");
    } catch (value) {
      if (this.disposed) return;
      const code = errorCodeOf(value);
      if (code.length > 0) reason.textContent = describeDbFailure(code);
      this.announce(`重试失败：${describeAppError(value, "数据库仍不可用，请检查数据库或从备份恢复")}`);
    } finally {
      if (!this.disposed) button.disabled = false;
    }
  }

  private async prepareRestore(button: HTMLButtonElement): Promise<void> {
    button.disabled = true;
    this.announce("正在读取备份列表…");
    try {
      const backups = await backupList();
      if (this.disposed) return;
      if (!Array.isArray(backups) || backups.length === 0) {
        this.announce("没有可用备份。请稍后重试，或检查备份目录后重新打开本页。");
        return;
      }
      this.openRestoreModal(backups);
      this.announce("请选择要恢复的备份并确认。");
    } catch (value) {
      if (this.disposed) return;
      this.announce(`无法读取备份列表：${describeAppError(value, "请稍后重试")}`);
    } finally {
      if (!this.disposed) button.disabled = false;
    }
  }

  private openRestoreModal(backups: BackupEntry[]): void {
    const content = el("div", "restore-dialog");
    content.append(
      el(
        "p",
        "restore-warning",
        "恢复将用所选备份覆盖主机与分组配置；原数据库文件会先保留为 pre-restore 副本。恢复成功后当前界面会重新加载。",
      ),
    );

    const field = el("label", "restore-field", "选择备份");
    const select = el("select", "restore-select");
    select.id = "recovery-restore-select";
    for (const entry of backups) {
      const option = el("option", undefined, backupOptionLabel(entry));
      option.value = entry.name;
      select.append(option);
    }
    field.append(select);
    const errorLine = el("p", "restore-error");
    errorLine.setAttribute("role", "alert");
    errorLine.setAttribute("aria-live", "assertive");
    content.append(field, errorLine);

    let restoreSucceeded = false;
    this.activeModal = openModal({
      title: "从备份恢复数据库",
      content,
      actions: [
        { label: "取消", kind: "default", autofocus: true },
        {
          label: "确认恢复",
          kind: "danger",
          onClick: async () => {
            const name = select.value;
            if (!name) {
              errorLine.textContent = "请选择一个备份后再确认恢复。";
              return false;
            }
            errorLine.textContent = "";
            try {
              const outcome = await backupRestore(name);
              restoreSucceeded = true;
              this.activeModal = null;
              const preserved = outcome.preservedOriginal
                ? `；原数据库文件已保留为 ${outcome.preservedOriginal} 副本`
                : "；原数据库文件未被覆盖";
              await this.notifyRecovered(
                `数据库已恢复（恢复主机 ${outcome.restoredHosts} 台${preserved}），正在重新加载…`,
              );
              return true;
            } catch (value) {
              errorLine.textContent = `恢复失败：${describeAppError(value, "请稍后重试")}。原数据库文件已保留，未被覆盖。`;
              return false;
            }
          },
        },
      ],
      onClose: () => {
        this.activeModal = null;
        if (!restoreSucceeded && !this.disposed) {
          this.announce("已取消从备份恢复；原数据库文件未改变。");
        }
      },
    });
  }

  /** 恢复成功提示 + 回调应用入口重新加载；回调失败时给出兜底文案。 */
  private async notifyRecovered(message: string): Promise<void> {
    this.announce(message);
    // 恢复成功后应用入口会重新加载并可能替换本面板：用跨页面保留的 toast
    // 保证用户能看到恢复成功/保留副本信息（复验 R1）。
    showToast(message, "info", 9000);
    try {
      await this.deps.onDatabaseRecovered();
    } catch {
      if (!this.disposed) {
        this.announce("数据库已恢复，但界面重新加载失败，请重试或重启应用。");
      }
    }
  }

  // ---------------------------------------------------------------- 辅助

  private button(label: string, id?: string, variant?: "secondary"): HTMLButtonElement {
    const button = el("button", `button${variant === "secondary" ? " button-secondary" : ""}`, label);
    button.type = "button";
    if (id) button.id = id;
    return button;
  }

  private announce(message: string): void {
    if (this.disposed) return;
    const target = this.statusEl ?? this.root.querySelector<HTMLElement>("#recovery-status");
    if (target) target.textContent = message;
    this.statusEl = target ?? this.statusEl;
  }

  private closeActiveModal(): void {
    const modal = this.activeModal;
    this.activeModal = null;
    modal?.close();
  }
}
