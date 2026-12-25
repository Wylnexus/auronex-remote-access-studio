//! 帮助与关于页（PRD §12 / RT-12-07、RT-12-10、RT-12-11、RT-12-12、RT-11-23、RT-09-05/06）。
//!
//! 单个可滚动页面 + 锚点导航，包含：
//! 1. 快捷键（`SHORTCUTS`，与实际实现核对）；
//! 2. 离线帮助（`HELP_TOPICS`，含指纹与 SFTP 冲突上下文提示）；
//! 3. 手动检查更新：只查官方稳定版发布源，展示版本/平台兼容性/发布说明；
//!    不自动下载/安装/回滚；打开官方发布页前必须经外部链接确认；
//! 4. 关于：应用名、版本、许可证（Auronex Proprietary License）、官方仓库/发布页（确认后打开）；
//!    缺省字段回退英文默认文案；
//! 5. 数据与卸载：卸载/保留指南、数据位置、创建备份、备份列表、从备份恢复
//!    （确认后执行，成功后回调 `onDataChanged`）、重置本地数据（先展示预览，
//!    输入“删除本地数据”+ 二次确认，成功后回调 `onDataChanged`）。
//!
//! 本页**不提供日志面板**：日志查看入口只在错误/异常退出提示中提供。
//! 本模块不直接使用 invoke/listen；所有 IPC 经 `services/tauri_api/app.ts`。

import {
  backupCreate,
  backupList,
  backupRestore,
  dataRetentionPreview,
  deleteLocalData,
  recoveryInspectDb,
  thirdPartyNotices,
  type AppInfo,
  type BackupEntry,
  type DataRetentionPreview,
  type DbInspection,
  type DeleteDataResult,
  type StartupStatus,
} from "../../services/tauri_api/app";
import {
  checkForUpdate,
  OFFICIAL_RELEASE_PAGE,
  type ReleaseInfo,
  type UpdateCheckResult,
} from "../../services/updateCheck";
import {
  HELP_OFFLINE_NOTE,
  HELP_TOPICS,
  LICENSE_NOTE,
  SHORTCUTS,
  UNINSTALL_GUIDE,
} from "./helpContent";
import { requestOpenExternal } from "./externalLink";
import {
  describeAppError,
  el,
  errorCodeOf,
  formatBytes,
  openModal,
  showToast,
  type ModalHandle,
} from "../recovery/ui";

/** 删除本地数据前必须在输入框中精确输入的短语（与后端校验一致）。 */
export const DELETE_DATA_PHRASE = "删除本地数据";

/** 点击删除按钮后的二次确认文案（不可撤销）。 */
export const DELETE_DATA_FINAL_CONFIRM =
  "确认删除本地数据？此操作不可撤销，主机与分组配置将被删除；私钥、SSH config、远端与 OS 凭据不会被删除。";

/** 从备份恢复前的确认说明（原数据库保留为 pre-restore 副本）。 */
export const RESTORE_CONFIRM_TEXT =
  "恢复将用所选备份覆盖主机与分组配置；数据库不可用或完整性检查失败时，原数据库文件会先保留为 pre-restore 副本；数据库可用且完整时以事务恢复（失败自动回滚，不替换文件）。";

export const OFFICIAL_REPO_URL_FALLBACK =
  "https://github.com/Wylnexus/auronex-remote-access-studio";

/** 缺少翻译/字段为空时的英文回退（RT-12-12）。 */
export const ABOUT_FALLBACK_EN = {
  name: "Auronex Remote Access Studio",
  version: "unknown",
  licensePending:
    "Auronex Proprietary License (free proprietary; Copyright (c) 2026 Wylnexus; see LICENSE). Third-party licenses are listed in docs/LICENSE_AUDIT.md.",
  license: "Auronex Proprietary License (see LICENSE); third-party licenses in docs/LICENSE_AUDIT.md.",
  repoUrl: OFFICIAL_REPO_URL_FALLBACK,
  releasePage: OFFICIAL_RELEASE_PAGE,
} as const;

export interface AboutView {
  name: string;
  version: string;
  license: string;
  licensePending: boolean;
  officialRepoUrl: string;
  officialReleasePage: string;
}

/** 解析关于信息；空字段回退英文默认文案（缺翻译回退英文，RT-12-12）。 */
export function resolveAboutView(info: AppInfo): AboutView {
  const name = info.name?.trim() || ABOUT_FALLBACK_EN.name;
  const version = info.version?.trim() || ABOUT_FALLBACK_EN.version;
  const licensePending = info.licensePending === true;
  const license =
    info.license?.trim() ||
    (licensePending ? ABOUT_FALLBACK_EN.licensePending : ABOUT_FALLBACK_EN.license);
  return {
    name,
    version,
    license,
    licensePending,
    officialRepoUrl: info.officialRepoUrl?.trim() || ABOUT_FALLBACK_EN.repoUrl,
    officialReleasePage: info.officialReleasePage?.trim() || ABOUT_FALLBACK_EN.releasePage,
  };
}

/** 输入框内容是否已满足“删除本地数据”确认短语（允许首尾空白）。 */
export function isDeletePhraseConfirmed(value: string): boolean {
  return value.trim() === DELETE_DATA_PHRASE;
}

/** 发布时间展示：缺省显示“未提供”，否则原样展示已校验的 UTC 字符串。 */
export function formatPublishedAt(value: string | null | undefined): string {
  return value && value.trim().length > 0 ? value.trim() : "未提供";
}

/** 平台兼容性说明：不兼容时明确说明当前平台暂无可用安装包，且绝不自动下载。 */
export function platformCompatibilityText(release: ReleaseInfo): string {
  const label = release.platformLabel?.trim() || "当前平台";
  const asset = release.assetName?.trim() || "";
  if (release.platformCompatible) {
    return asset
      ? `当前平台有可用官方安装包（${label}）：${asset}。应用不会自动下载或安装，请在官方发布页手动获取。`
      : `当前平台（${label}）有可用官方安装包；应用不会自动下载或安装，请在官方发布页手动获取。`;
  }
  return `当前平台暂无可用官方安装包（${label}）；应用不会自动下载或安装，也不会自动选择其它平台的资产。`;
}

/** 备份条目的辅助信息：时间 · 大小。 */
export function backupRowMeta(entry: BackupEntry): string {
  const time = entry.createdAt && entry.createdAt.trim().length > 0 ? entry.createdAt.trim() : "时间未知";
  return `时间：${time} · 大小：${formatBytes(entry.sizeBytes)}`;
}

/** 删除结果文案：列出已删除项；部分失败时如实说明"部分删除"，不谎报全部成功。 */
export function describeDeleteResult(result: DeleteDataResult): string {
  const deleted = Array.isArray(result.deleted) ? result.deleted.filter((item) => item.trim().length > 0) : [];
  const incomplete = result.incomplete === true;
  if (deleted.length === 0) {
    return incomplete
      ? "未删除任何项；部分本地数据未能删除，请检查数据目录权限后重试。"
      : "未删除任何项（可能已不存在）。";
  }
  if (incomplete) {
    return `部分删除：已删除 ${deleted.join("、")}；其余项未能删除，请检查数据目录权限后重试。`;
  }
  return `已删除：${deleted.join("、")}。`;
}

/** 数据库完整性只读检查结果 → 简短中文说明（RT-11-16）。 */
export function describeDbIntegrity(inspection: DbInspection): string {
  switch (inspection.integrity) {
    case "ok":
      return "数据库完整性检查通过（只读检查，未修改任何文件）。";
    case "corrupt":
      return "检测到数据库损坏。创建备份已暂停；请从备份恢复（恢复前会保留原数据库文件的 pre-restore 副本）或联系支持。";
    case "unreadable":
      return "无法以只读方式读取数据库文件（可能被占用或权限不足）；请关闭占用程序或检查数据目录权限后重试。";
    case "missing":
      return "数据库文件不存在（可能位于恢复模式或尚未创建）；请从备份恢复或重试。";
    default:
      return `数据库检查结果未知（${inspection.integrity}）；未修改任何文件。`;
  }
}

export interface HelpPageDeps {
  appInfo: AppInfo;
  startup: StartupStatus;
  onBack: () => void;
  onDataChanged: () => Promise<void> | void;
}

export class HelpPage {
  private readonly root: HTMLElement;
  private readonly deps: HelpPageDeps;
  private disposed = false;
  private activeModal: ModalHandle | null = null;
  private checkingUpdate = false;
  private backups: BackupEntry[] = [];
  private backupBusy = false;
  private deleting = false;

  constructor(root: HTMLElement, deps: HelpPageDeps) {
    this.root = root;
    this.deps = deps;
  }

  async init(): Promise<void> {
    if (this.disposed) return;
    this.renderShell();
    this.bindStaticControls();
    this.renderShortcuts();
    this.renderTopics();
    this.renderAbout();
    this.renderDataStatic();
    await Promise.all([this.loadRetentionPreview(), this.refreshBackups(true)]);
  }

  /** 关闭弹窗、解绑页面并清空；之后异步回调不再触碰 DOM。 */
  dispose(): void {
    this.disposed = true;
    const modal = this.activeModal;
    this.activeModal = null;
    modal?.close();
    this.root.innerHTML = "";
  }

  // ---------------------------------------------------------------- 骨架

  private renderShell(): void {
    this.root.innerHTML = `
      <section class="help-page" aria-labelledby="help-title">
        <div class="help-topbar">
          <button id="help-back" type="button" class="button">← 返回主机</button>
          <h2 id="help-title">帮助与关于</h2>
        </div>
        <nav class="help-toc" aria-label="帮助页目录">
          <a href="#help-shortcuts">快捷键</a>
          <a href="#help-offline">离线帮助</a>
          <a href="#help-update">检查更新</a>
          <a href="#help-about">关于</a>
          <a href="#help-data">数据与卸载</a>
        </nav>

        <section id="help-shortcuts" class="help-section" aria-labelledby="help-shortcuts-title">
          <h3 id="help-shortcuts-title">快捷键</h3>
          <div id="help-shortcut-table" class="help-table-wrap"></div>
        </section>

        <section id="help-offline" class="help-section" aria-labelledby="help-offline-title">
          <h3 id="help-offline-title">离线帮助</h3>
          <p id="help-offline-note" class="help-note"></p>
          <div id="help-topics" class="help-topics"></div>
        </section>

        <section id="help-update" class="help-section" aria-labelledby="help-update-title">
          <h3 id="help-update-title">检查更新</h3>
          <p class="help-note">仅在你手动点击“检查更新”时访问官方发布源（GitHub Releases）；不自动检查、不自动下载、不自动安装或回滚，也不会自动重试。检查过程不会上传主机、凭据或终端内容。</p>
          <div class="help-update-controls">
            <button id="help-check-update" type="button" class="button">检查更新</button>
            <span id="help-update-status" class="help-status" role="status" aria-live="polite"></span>
          </div>
          <div id="help-update-result" class="help-update-result"></div>
        </section>

        <section id="help-about" class="help-section" aria-labelledby="help-about-title">
          <h3 id="help-about-title">关于</h3>
          <dl id="help-about-list" class="about-list"></dl>
          <p id="help-license-note" class="help-note"></p>
          <div class="help-backup-actions">
            <button id="help-third-party-notices" type="button" class="button button-secondary">查看第三方通知</button>
          </div>
          <p id="help-notices-status" class="help-status" role="status" aria-live="polite"></p>
          <p id="help-offline-about" class="help-note"></p>
        </section>

        <section id="help-data" class="help-section" aria-labelledby="help-data-title">
          <h3 id="help-data-title">数据与卸载</h3>
          <h4>卸载与数据保留</h4>
          <ul id="help-uninstall-guide" class="help-guide-list"></ul>
          <h4>本地数据位置</h4>
          <p class="help-hint">本地数据库（主机与分组）、日志与备份均位于本机数据目录；日志默认最多保留 7 天并限制总量与单文件轮转。备份不包含密码、私钥内容、passphrase 或 OS 凭据。</p>
          <dl id="help-data-paths" class="data-paths"></dl>

          <h4>数据库完整性检查</h4>
          <p class="help-hint">只读执行 SQLite 完整性检查，不修改、不重建数据库文件；创建备份与从备份恢复前也会执行完整性检查。检查不通过时不会创建备份。</p>
          <div class="help-backup-actions">
            <button id="help-db-inspect" type="button" class="button button-secondary">检查本地数据库</button>
          </div>
          <p id="help-db-inspect-status" class="help-status" role="status" aria-live="polite"></p>

          <h4>本地备份</h4>
          <p class="help-hint">备份仅包含主机与分组配置，不包含密码、私钥、passphrase 或 OS 凭据。数据库不可用或完整性检查失败时，恢复前会先把原数据库文件保留为 pre-restore 副本；数据库可用且完整时以事务恢复，失败自动回滚、不替换文件。</p>
          <div class="help-backup-actions">
            <button id="help-backup-create" type="button" class="button">创建备份</button>
            <button id="help-backup-refresh" type="button" class="button button-secondary">刷新备份列表</button>
          </div>
          <p id="help-backup-status" class="help-status" role="status" aria-live="polite"></p>
          <ul id="help-backup-list" class="help-backup-list" aria-label="本地备份列表"></ul>

          <div class="help-danger-zone">
            <h4>重置本地数据</h4>
            <div id="help-retention-preview" class="help-retention-preview"></div>
            <label class="help-delete-label" for="help-delete-input">输入“删除本地数据”以启用删除按钮</label>
            <input id="help-delete-input" class="help-delete-input" type="text" autocomplete="off" spellcheck="false" placeholder="删除本地数据" aria-describedby="help-delete-hint" />
            <p id="help-delete-hint" class="help-hint">删除仅限本应用本地数据；私钥文件、SSH config、远端数据与 OS 凭据不会被删除，OS 凭据需在系统凭据管理器中单独删除。</p>
            <button id="help-delete-data" type="button" class="button button-danger" disabled>删除本地数据</button>
            <p id="help-delete-status" class="help-status" role="status" aria-live="polite"></p>
          </div>

          <p class="help-note">错误日志查看入口仅在出现错误、异常退出或恢复提示时提供；本页不提供日志面板。</p>
        </section>
      </section>`;
  }

  private bindStaticControls(): void {
    this.root.querySelector<HTMLButtonElement>("#help-back")?.addEventListener("click", () => {
      this.deps.onBack();
    });
    this.root.querySelector<HTMLButtonElement>("#help-check-update")?.addEventListener("click", () => {
      void this.checkUpdate();
    });
    this.root.querySelector<HTMLButtonElement>("#help-backup-create")?.addEventListener("click", () => {
      void this.createBackup();
    });
    this.root.querySelector<HTMLButtonElement>("#help-backup-refresh")?.addEventListener("click", () => {
      void this.refreshBackups(true);
    });
    this.root.querySelector<HTMLButtonElement>("#help-db-inspect")?.addEventListener("click", () => {
      void this.inspectDatabase();
    });
    this.root.querySelector<HTMLButtonElement>("#help-third-party-notices")?.addEventListener("click", () => {
      void this.showThirdPartyNotices();
    });

    const input = this.root.querySelector<HTMLInputElement>("#help-delete-input");
    const deleteButton = this.root.querySelector<HTMLButtonElement>("#help-delete-data");
    input?.addEventListener("input", () => {
      if (deleteButton) {
        deleteButton.disabled = this.deleting || !isDeletePhraseConfirmed(input.value);
      }
    });
    deleteButton?.addEventListener("click", () => {
      void this.deleteLocalData();
    });
  }

  // ---------------------------------------------------------------- 静态内容

  private renderShortcuts(): void {
    const host = this.root.querySelector<HTMLElement>("#help-shortcut-table");
    if (!host) return;
    const table = el("table", "help-shortcuts-table");
    const thead = el("thead");
    const headRow = el("tr");
    for (const label of ["键位", "行为", "生效范围"]) {
      const th = el("th", undefined, label);
      th.scope = "col";
      headRow.append(th);
    }
    thead.append(headRow);
    const tbody = el("tbody");
    for (const entry of SHORTCUTS) {
      const row = el("tr");
      const keysCell = el("td");
      keysCell.append(el("kbd", "help-kbd", entry.keys));
      row.append(keysCell, el("td", undefined, entry.action), el("td", undefined, entry.scope));
      tbody.append(row);
    }
    table.append(thead, tbody);
    host.replaceChildren(table);
  }

  private renderTopics(): void {
    const note = this.root.querySelector<HTMLElement>("#help-offline-note");
    if (note) note.textContent = HELP_OFFLINE_NOTE;
    const host = this.root.querySelector<HTMLElement>("#help-topics");
    if (!host) return;
    host.replaceChildren();
    for (const topic of HELP_TOPICS) {
      const article = el("article", "help-topic");
      article.id = `help-topic-${topic.id}`;
      article.append(el("h4", undefined, topic.title));
      for (const paragraph of topic.paragraphs) {
        article.append(el("p", undefined, paragraph));
      }
      host.append(article);
    }
  }

  private renderAbout(): void {
    const about = resolveAboutView(this.deps.appInfo);
    const list = this.root.querySelector<HTMLElement>("#help-about-list");
    if (list) {
      list.replaceChildren();
      this.appendAboutRow(list, "应用名", about.name);
      this.appendAboutRow(list, "版本", about.version);
      const licenseRow = el("dd", "about-license");
      licenseRow.append(el("span", undefined, about.license));
      if (about.licensePending) {
        licenseRow.append(" ", el("span", "status-badge status-pending", "许可证待确认"));
      } else {
        licenseRow.append(" ", el("span", "status-badge status-ok", "免费专有授权"));
      }
      list.append(el("dt", undefined, "许可证"), licenseRow);

      this.appendLinkRow(list, "官方仓库", about.officialRepoUrl, "打开官方仓库");
      this.appendLinkRow(list, "官方发布页", about.officialReleasePage, "打开官方发布页");
    }

    const licenseNote = this.root.querySelector<HTMLElement>("#help-license-note");
    if (licenseNote) licenseNote.textContent = LICENSE_NOTE;
    const offlineNote = this.root.querySelector<HTMLElement>("#help-offline-about");
    if (offlineNote) offlineNote.textContent = HELP_OFFLINE_NOTE;
  }

  private appendAboutRow(list: HTMLElement, label: string, value: string): void {
    list.append(el("dt", undefined, label), el("dd", undefined, value));
  }

  private appendLinkRow(list: HTMLElement, label: string, url: string, buttonLabel: string): void {
    const dd = el("dd", "about-link");
    dd.append(el("code", "link-url", url));
    const button = el("button", "button button-secondary link-button", buttonLabel);
    button.type = "button";
    button.setAttribute("aria-label", `${buttonLabel}（${url}）`);
    button.addEventListener("click", () => {
      void requestOpenExternal(url);
    });
    dd.append(button);
    list.append(el("dt", undefined, label), dd);
  }

  private renderDataStatic(): void {
    const guide = this.root.querySelector<HTMLElement>("#help-uninstall-guide");
    if (guide) {
      guide.replaceChildren();
      for (const step of UNINSTALL_GUIDE) {
        guide.append(el("li", undefined, step));
      }
    }
    const paths = this.root.querySelector<HTMLElement>("#help-data-paths");
    if (paths) {
      paths.replaceChildren();
      const rows: Array<[string, string]> = [
        ["数据目录", this.deps.startup.dataDir || "（未知）"],
        ["日志目录", this.deps.startup.logDir || "（未知）"],
        ["备份目录", this.deps.startup.backupDir || "（未知）"],
      ];
      for (const [label, value] of rows) {
        const dd = el("dd");
        dd.append(el("code", "full-path", value));
        paths.append(el("dt", undefined, label), dd);
      }
    }
  }

  // ---------------------------------------------------------------- 检查更新

  private async checkUpdate(): Promise<void> {
    if (this.checkingUpdate || this.disposed) return;
    this.checkingUpdate = true;
    const button = this.root.querySelector<HTMLButtonElement>("#help-check-update");
    const status = this.root.querySelector<HTMLElement>("#help-update-status");
    const resultHost = this.root.querySelector<HTMLElement>("#help-update-result");
    if (button) {
      button.disabled = true;
      button.textContent = "正在检查…";
    }
    if (status) status.textContent = "正在检查更新…";
    try {
      const result = await checkForUpdate({
        currentVersion: this.deps.appInfo.version,
        platform: {
          os: this.deps.startup.environment.os,
          arch: this.deps.startup.environment.arch,
        },
      });
      if (this.disposed) return;
      this.renderUpdateResult(result, status, resultHost);
    } catch (value) {
      if (this.disposed) return;
      if (status) status.textContent = `检查更新失败：${describeAppError(value, "请稍后重试")}`;
      if (resultHost) {
        resultHost.replaceChildren(
          el("p", "help-hint", "检查更新失败不影响其它功能；应用不会自动重试。可再次点击“检查更新”。"),
        );
      }
    } finally {
      this.checkingUpdate = false;
      if (!this.disposed) {
        const current = this.root.querySelector<HTMLButtonElement>("#help-check-update");
        if (current) {
          current.disabled = false;
          current.textContent = "检查更新";
        }
      }
    }
  }

  private renderUpdateResult(
    result: UpdateCheckResult,
    status: HTMLElement | null,
    resultHost: HTMLElement | null,
  ): void {
    if (!resultHost) return;
    resultHost.replaceChildren();

    if (result.kind === "unavailable") {
      if (status) status.textContent = `检查更新失败：${result.reason}`;
      resultHost.append(
        el(
          "p",
          "help-hint",
          `更新检查未成功（${result.reason}，代码：${result.detailCode}）。不影响其它功能；不会自动重试，可再次点击“检查更新”。`,
        ),
      );
      return;
    }

    const release = result.release;
    if (status) {
      status.textContent =
        result.kind === "update-available"
          ? `发现新版本 ${release.version}`
          : `已是最新版本（${result.currentVersion}）`;
    }

    const meta = el("dl", "release-meta");
    const addMeta = (label: string, value: string): void => {
      meta.append(el("dt", undefined, label), el("dd", undefined, value));
    };
    addMeta("当前版本", result.currentVersion || this.deps.appInfo.version);
    addMeta("最新版本", release.version);
    if (release.tagName && release.tagName !== release.version) {
      addMeta("发布标签", release.tagName);
    }
    addMeta("发布时间", formatPublishedAt(release.publishedAt));
    addMeta("平台兼容性", platformCompatibilityText(release));
    resultHost.append(meta);

    const notesBlock = el("div", "release-notes-block");
    notesBlock.append(el("h4", undefined, "发布说明"));
    const notes = el("pre", "release-notes");
    notes.tabIndex = 0;
    notes.setAttribute("aria-label", "发布说明");
    notes.textContent = release.notes.trim().length > 0 ? release.notes : "本次发布未提供发布说明。";
    notesBlock.append(notes);
    resultHost.append(notesBlock);

    const actions = el("div", "help-update-actions");
    const openButton = el("button", "button", "打开官方发布页");
    openButton.type = "button";
    openButton.addEventListener("click", () => {
      // 先展示完整目标地址并确认；只有用户确认后才调用系统浏览器。
      void requestOpenExternal(release.releasePageUrl);
    });
    actions.append(openButton);
    resultHost.append(actions);
    resultHost.append(
      el(
        "p",
        "help-hint",
        "应用不会自动下载、安装或回滚更新；只有你确认后才会用系统浏览器打开官方发布页。",
      ),
    );
  }

  // ---------------------------------------------------------------- 备份

  private setBackupStatus(message: string): void {
    const status = this.root.querySelector<HTMLElement>("#help-backup-status");
    if (status) status.textContent = message;
  }

  private async refreshBackups(showLoading: boolean): Promise<void> {
    if (this.disposed) return;
    if (showLoading) this.setBackupStatus("正在读取备份列表…");
    try {
      const list = await backupList();
      if (this.disposed) return;
      this.backups = Array.isArray(list) ? list : [];
      this.renderBackupList();
      if (showLoading) this.setBackupStatus(this.backups.length > 0 ? `共 ${this.backups.length} 个本地备份。` : "");
    } catch (value) {
      if (this.disposed) return;
      this.backups = [];
      this.renderBackupList();
      this.setBackupStatus(`无法读取备份列表：${describeAppError(value, "请稍后重试")}`);
    }
  }

  private renderBackupList(): void {
    const list = this.root.querySelector<HTMLElement>("#help-backup-list");
    if (!list) return;
    list.replaceChildren();
    if (this.backups.length === 0) {
      list.append(el("li", "help-empty", "暂无本地备份。"));
      return;
    }
    for (const entry of this.backups) {
      const item = el("li", "help-backup-item");
      const info = el("div", "help-backup-info");
      info.append(el("span", "backup-name", entry.name), el("span", "backup-meta", backupRowMeta(entry)));
      const restoreButton = el("button", "button button-secondary backup-restore-btn", "从备份恢复");
      restoreButton.type = "button";
      restoreButton.setAttribute("aria-label", `从备份恢复：${entry.name}`);
      restoreButton.disabled = this.backupBusy || this.deleting;
      restoreButton.addEventListener("click", () => {
        this.openRestoreConfirm(entry);
      });
      item.append(info, restoreButton);
      list.append(item);
    }
  }

  private async createBackup(): Promise<void> {
    if (this.disposed) return;
    const button = this.root.querySelector<HTMLButtonElement>("#help-backup-create");
    if (button?.disabled) return;
    if (button) button.disabled = true;
    this.setBackupStatus("正在创建备份…");
    try {
      const entry = await backupCreate();
      if (this.disposed) return;
      this.setBackupStatus(`已创建备份：${entry.name}（${formatBytes(entry.sizeBytes)}）。`);
      await this.refreshBackups(false);
    } catch (value) {
      if (this.disposed) return;
      this.setBackupStatus(`创建备份失败：${describeAppError(value, "请稍后重试")}`);
    } finally {
      if (!this.disposed && button) button.disabled = false;
    }
  }

  private openRestoreConfirm(entry: BackupEntry): void {
    if (this.backupBusy || this.deleting || this.disposed) return;
    const content = el("div", "restore-dialog");
    content.append(
      el(
        "p",
        "restore-warning",
        `${RESTORE_CONFIRM_TEXT}恢复将使用备份“${entry.name}”；恢复成功后当前界面会重新加载。`,
      ),
    );
    content.append(el("p", "help-hint", `备份信息：${backupRowMeta(entry)}。`));
    const errorLine = el("p", "restore-error");
    errorLine.setAttribute("role", "alert");
    errorLine.setAttribute("aria-live", "assertive");
    content.append(errorLine);

    let restored = false;
    this.activeModal = openModal({
      title: "从备份恢复",
      content,
      actions: [
        { label: "取消", kind: "default", autofocus: true },
        {
          label: "确认恢复",
          kind: "danger",
          onClick: async () => {
            this.backupBusy = true;
            try {
              const outcome = await backupRestore(entry.name);
              restored = true;
              this.activeModal = null;
              const preserved = outcome.preservedOriginal
                ? `；原数据库已保留为 ${outcome.preservedOriginal} 副本`
                : "；原数据库文件未被覆盖";
              const message = `已从备份恢复（恢复主机 ${outcome.restoredHosts} 台${preserved}），正在重新加载…`;
              this.setBackupStatus(message);
              // 页面随后会切换回主机列表：用跨页面保留的 toast 确保用户看到恢复结果。
              showToast(message, "info", 9000);
              try {
                await this.deps.onDataChanged();
              } catch {
                if (!this.disposed) {
                  this.setBackupStatus("数据库已恢复，但界面重新加载失败，请重试或重启应用。");
                }
              }
              return true;
            } catch (value) {
              const reason = describeAppError(value, "请稍后重试");
              errorLine.textContent = `恢复失败：${reason}。原数据库文件已保留，未被覆盖。`;
              this.setBackupStatus(`从备份恢复失败：${reason}`);
              return false;
            } finally {
              this.backupBusy = false;
            }
          },
        },
      ],
      onClose: () => {
        this.activeModal = null;
        if (!restored && !this.disposed) {
          this.setBackupStatus("已取消从备份恢复；数据未改变。");
        }
      },
    });
  }

  // ---------------------------------------------------------------- 数据保留与删除

  private async loadRetentionPreview(): Promise<void> {
    if (this.disposed) return;
    const container = this.root.querySelector<HTMLElement>("#help-retention-preview");
    if (!container) return;
    container.replaceChildren(el("p", "help-hint", "正在读取将删除/将保留的数据清单…"));
    try {
      const preview = await dataRetentionPreview();
      if (this.disposed) return;
      this.renderRetentionPreview(preview);
    } catch (value) {
      if (this.disposed) return;
      const wrap = el("div", "help-retention-error");
      wrap.append(
        el("p", "help-status help-status-error", `无法读取数据保留清单：${describeAppError(value, "请稍后重试")}`),
      );
      const retryButton = el("button", "button button-secondary", "重试读取");
      retryButton.type = "button";
      retryButton.addEventListener("click", () => {
        void this.loadRetentionPreview();
      });
      wrap.append(retryButton);
      container.replaceChildren(wrap);
    }
  }

  private renderRetentionPreview(preview: DataRetentionPreview): void {
    const container = this.root.querySelector<HTMLElement>("#help-retention-preview");
    if (!container) return;
    container.replaceChildren();
    container.append(
      el("p", "help-hint", `数据目录：${preview.dataDir || this.deps.startup.dataDir || "（未知）"}`),
    );
    const grid = el("div", "retention-grid");
    grid.append(this.retentionColumn("将被删除", preview.willDelete, "retention-delete"));
    grid.append(this.retentionColumn("将保留", preview.willKeep, "retention-keep"));
    container.append(grid);
    container.append(
      el(
        "p",
        "credential-note",
        preview.credentialNote || "OS 凭据默认保留，需在系统凭据管理器中单独删除。",
      ),
    );
  }

  private retentionColumn(title: string, items: string[], className: string): HTMLElement {
    const column = el("div", `retention-column ${className}`);
    column.append(el("h5", undefined, title));
    const list = el("ul", "retention-list");
    const entries = Array.isArray(items) ? items : [];
    if (entries.length === 0) {
      list.append(el("li", "help-empty", "（无）"));
    } else {
      for (const item of entries) {
        list.append(el("li", undefined, item));
      }
    }
    column.append(list);
    return column;
  }

  private setDeleteStatus(message: string): void {
    const status = this.root.querySelector<HTMLElement>("#help-delete-status");
    if (status) status.textContent = message;
  }

  private setBackupControlsDisabled(disabled: boolean): void {
    const createButton = this.root.querySelector<HTMLButtonElement>("#help-backup-create");
    if (createButton) createButton.disabled = disabled;
    this.root.querySelectorAll<HTMLButtonElement>(".backup-restore-btn").forEach((button) => {
      button.disabled = disabled || this.backupBusy;
    });
  }

  private async deleteLocalData(): Promise<void> {
    if (this.deleting || this.disposed) return;
    const input = this.root.querySelector<HTMLInputElement>("#help-delete-input");
    const button = this.root.querySelector<HTMLButtonElement>("#help-delete-data");
    if (!input || !button) return;
    if (!isDeletePhraseConfirmed(input.value)) {
      this.setDeleteStatus(`请先在输入框中输入“${DELETE_DATA_PHRASE}”以启用删除按钮。`);
      return;
    }

    // 二次确认：取消则绝不调用删除命令。
    const confirmed = window.confirm(DELETE_DATA_FINAL_CONFIRM);
    if (!confirmed) {
      this.setDeleteStatus("已取消删除；本地数据未被删除。");
      return;
    }

    this.deleting = true;
    button.disabled = true;
    input.disabled = true;
    this.setBackupControlsDisabled(true);
    this.setDeleteStatus("正在删除本地数据…");
    try {
      const result = await deleteLocalData(DELETE_DATA_PHRASE);
      if (this.disposed) return;
      const message = `${describeDeleteResult(result)}私钥文件、SSH config、远端数据与 OS 凭据未被删除；OS 凭据需在系统凭据管理器中单独删除。`;
      this.setDeleteStatus(message);
      // 删除后界面会重新加载并回到主机列表：用跨页面保留的 toast 展示
      // "部分删除/已删除"结果，避免用户看不到 incomplete 警告（复验 R1）。
      showToast(message, result.incomplete ? "error" : "info", 9000);
      input.value = "";
      button.disabled = true;
      // 刷新保留清单与备份列表（数据库已重建为空库，备份与日志已删除）。
      await this.loadRetentionPreview();
      await this.refreshBackups(false);
      try {
        await this.deps.onDataChanged();
      } catch {
        if (!this.disposed) {
          this.setDeleteStatus("本地数据已删除，但界面刷新失败，请重试或重启应用。");
        }
      }
    } catch (value) {
      if (this.disposed) return;
      const code = errorCodeOf(value);
      const fallback =
        code === "confirmation_required"
          ? "确认短语不匹配，本地数据未被删除"
          : "本地数据未被删除，请稍后重试";
      this.setDeleteStatus(`删除失败：${describeAppError(value, fallback)}`);
    } finally {
      this.deleting = false;
      if (!this.disposed) {
        input.disabled = false;
        button.disabled = !isDeletePhraseConfirmed(input.value);
        this.setBackupControlsDisabled(false);
      }
    }
  }

  /** 只读检查本地数据库完整性（RT-11-16 / RT-11-11）；不修改任何文件。 */
  private async inspectDatabase(): Promise<void> {
    const button = this.root.querySelector<HTMLButtonElement>("#help-db-inspect");
    const status = this.root.querySelector<HTMLElement>("#help-db-inspect-status");
    if (!button || !status || this.disposed) return;
    button.disabled = true;
    status.textContent = "正在检查数据库完整性（只读）…";
    try {
      const inspection = await recoveryInspectDb();
      if (this.disposed) return;
      status.textContent = describeDbIntegrity(inspection);
    } catch (value) {
      if (this.disposed) return;
      status.textContent = `检查失败：${describeAppError(value, "请稍后重试")}；未修改任何文件。`;
    } finally {
      if (!this.disposed) button.disabled = false;
    }
  }

  /**
   * 应用内查看第三方组件许可证与版权通知（RT-15-04、PRD §15）。
   * 内容由 `third_party_notices` 命令返回（编译期嵌入 THIRD-PARTY-NOTICES.md），
   * 与安装包/发布包内文件同源；不联网、只读、不修改任何数据。
   */
  private async showThirdPartyNotices(): Promise<void> {
    const button = this.root.querySelector<HTMLButtonElement>("#help-third-party-notices");
    if (button) button.disabled = true;
    try {
      const doc = await thirdPartyNotices();
      if (this.disposed) return;
      const content = el("div", "notices-dialog");
      content.append(
        el(
          "p",
          "help-hint",
          "以下为随应用分发的第三方组件许可证、版权声明与通知全文（与仓库根 THIRD-PARTY-NOTICES.md 同源）。应用自身许可证为 Auronex Proprietary License（免费专有授权，Copyright (c) 2026 Wylnexus；见根 LICENSE）。",
        ),
      );
      const pre = el("pre", "notices-text");
      pre.tabIndex = 0;
      pre.setAttribute("aria-label", doc.title);
      pre.textContent = doc.content;
      content.append(pre);
      this.activeModal = openModal({
        title: doc.title,
        content,
        wide: true,
        actions: [{ label: "关闭", kind: "default", autofocus: true }],
        onClose: () => {
          this.activeModal = null;
        },
      });
    } catch (value) {
      if (this.disposed) return;
      const status = this.root.querySelector<HTMLElement>("#help-notices-status");
      if (status) {
        status.textContent = `无法读取第三方通知：${describeAppError(value, "请稍后重试")}`;
      }
    } finally {
      if (!this.disposed && button) button.disabled = false;
    }
  }
}
