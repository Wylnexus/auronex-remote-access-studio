import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  ABOUT_FALLBACK_EN,
  DELETE_DATA_FINAL_CONFIRM,
  DELETE_DATA_PHRASE,
  backupRowMeta,
  describeDbIntegrity,
  describeDeleteResult,
  formatPublishedAt,
  isDeletePhraseConfirmed,
  platformCompatibilityText,
  resolveAboutView,
} from "../pages/help/helpPage";
import { describeExternalOpenError } from "../pages/help/externalLink";
import {
  backupOptionLabel,
  describeDbFailure,
  describeDbInspection,
  describeTransferKind,
  describeTransferStatus,
} from "../pages/recovery/recoveryPanel";
import { describeLogView, formatLogViewContent } from "../pages/recovery/logViewer";
import { formatBytes } from "../pages/recovery/ui";
import type { AppInfo, BackupEntry, DbInspection } from "../services/tauri_api/app";
import type { ReleaseInfo } from "../services/updateCheck";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");

function read(relative: string): string {
  return readFileSync(resolve(root, relative), "utf8");
}

function release(overrides: Partial<ReleaseInfo> = {}): ReleaseInfo {
  return {
    version: "0.2.0",
    tagName: "v0.2.0",
    releasePageUrl: "https://github.com/Wylnexus/auronex-remote-access-studio/releases/tag/v0.2.0",
    publishedAt: "2026-12-20T10:00:00Z",
    notes: "修复若干问题",
    platformCompatible: true,
    assetName: "auronex-remote-access-studio_0.2.0_aarch64.dmg",
    platformLabel: "macOS（aarch64）DMG",
    ...overrides,
  };
}

function appInfo(overrides: Partial<AppInfo> = {}): AppInfo {
  return {
    name: "Auronex Remote Access Studio",
    version: "0.1.0",
    license: "Auronex Proprietary License（免费专有授权，Copyright (c) 2026 Wylnexus）",
    licensePending: false,
    officialReleasePage: "https://github.com/Wylnexus/auronex-remote-access-studio/releases",
    officialRepoUrl: "https://github.com/Wylnexus/auronex-remote-access-studio",
    ...overrides,
  };
}

function inspection(overrides: Partial<DbInspection> = {}): DbInspection {
  return {
    exists: true,
    sizeBytes: 4096,
    integrity: "corrupt",
    detailCode: null,
    ...overrides,
  };
}

describe("恢复面板：数据库失败码与检查结果映射（RT-11-16）", () => {
  it("已知 failureCode 映射为契约规定的中文原因", () => {
    expect(describeDbFailure("database_corrupt")).toBe("本地数据库疑似损坏，原文件已保留，未被覆盖");
    expect(describeDbFailure("database_too_new")).toBe("数据库由更新版本创建，已阻止写入");
    expect(describeDbFailure("database_busy")).toBe("数据库被占用");
    expect(describeDbFailure("database_io")).toBe("无法访问数据库文件（检查数据目录权限）");
    expect(describeDbFailure("unknown")).toBe("无法打开本地数据库");
  });

  it("缺失或未知 code 有安全兜底，不显示空白或成功语义", () => {
    expect(describeDbFailure(null)).toBe("无法打开本地数据库");
    expect(describeDbFailure(undefined)).toBe("无法打开本地数据库");
    expect(describeDbFailure("weird")).toBe("无法打开本地数据库（weird）");
  });

  it("检查结果覆盖 ok/corrupt/unreadable/missing，原文件不暗示被覆盖", () => {
    expect(describeDbInspection(inspection({ integrity: "ok" })).statusLabel).toBe("完整性检查通过");
    expect(describeDbInspection(inspection({ integrity: "ok" })).description).toContain("未修改文件");

    const corrupt = describeDbInspection(inspection({ integrity: "corrupt" }));
    expect(corrupt.statusLabel).toBe("疑似损坏");
    expect(corrupt.description).toContain("原文件已保留，未被覆盖");
    expect(corrupt.description).toContain("4.0 KB");

    const unreadable = describeDbInspection(inspection({ integrity: "unreadable", sizeBytes: null }));
    expect(unreadable.statusLabel).toBe("无法读取");
    expect(unreadable.description).toContain("文件未被修改");

    const missing = describeDbInspection(inspection({ integrity: "missing", exists: false, sizeBytes: null }));
    expect(missing.statusLabel).toBe("文件缺失");
    expect(missing.description).toContain("不会自动重建或覆盖");
  });
});

describe("恢复面板：未完成传输映射（RT-11-15）", () => {
  it("类型映射 upload/download，其它类型不伪装", () => {
    expect(describeTransferKind("upload")).toBe("上传");
    expect(describeTransferKind("download")).toBe("下载");
    expect(describeTransferKind("move")).toContain("未知类型");
  });

  it("状态映射 interrupted/unknown，其它状态不显示为成功", () => {
    expect(describeTransferStatus("interrupted")).toBe("已中断");
    expect(describeTransferStatus("unknown")).toBe("结果未知");
    expect(describeTransferStatus("completed")).not.toContain("成功");
    expect(describeTransferStatus("completed")).toContain("未完成");
    expect(describeTransferStatus("")).toBe("未完成");
  });

  it("备份下拉项包含名称、时间与大小", () => {
    const entry: BackupEntry = { name: "auronex-backup-20261220-100000.json", sizeBytes: 2048, createdAt: "2026-12-20T10:00:00Z" };
    expect(backupOptionLabel(entry)).toBe("auronex-backup-20261220-100000.json（2026-12-20T10:00:00Z，2.0 KB）");
    expect(backupOptionLabel({ name: "a.json", sizeBytes: 0, createdAt: null })).toContain("时间未知");
  });
});

describe("日志查看器纯映射（RT-11-20）", () => {
  it("空日志显示固定文案，非空原样保留换行", () => {
    expect(formatLogViewContent({ lines: [] })).toBe("暂无本地错误日志");
    expect(formatLogViewContent({ lines: ["a", "b"] })).toBe("a\nb");
  });

  it("截断时提示仅显示最近部分；未截断展示行数与大小", () => {
    const truncated = describeLogView({ lines: ["x"], truncated: true, totalBytes: 70_000 });
    expect(truncated).toContain("仅显示最近部分");
    expect(truncated).toContain("68.4 KB");
    const normal = describeLogView({ lines: ["x", "y"], truncated: false, totalBytes: 100 });
    expect(normal).toContain("共 2 行");
    expect(describeLogView({ lines: [], truncated: false, totalBytes: 0 })).toBe("");
  });
});

describe("帮助页纯映射（RT-12-07、RT-12-12、RT-11-23）", () => {
  it("删除确认短语必须精确匹配“删除本地数据”（允许首尾空白）", () => {
    expect(isDeletePhraseConfirmed("删除本地数据")).toBe(true);
    expect(isDeletePhraseConfirmed("  删除本地数据  ")).toBe(true);
    expect(isDeletePhraseConfirmed("删除本地数据！")).toBe(false);
    expect(isDeletePhraseConfirmed("删除")).toBe(false);
    expect(isDeletePhraseConfirmed("")).toBe(false);
    expect(DELETE_DATA_PHRASE).toBe("删除本地数据");
    expect(DELETE_DATA_FINAL_CONFIRM).toContain("此操作不可撤销");
    expect(DELETE_DATA_FINAL_CONFIRM).toContain("本机加密保存的密码将被删除");
  });

  it("平台兼容性：兼容时说明不自动下载；不兼容时明确暂无安装包", () => {
    const compatible = platformCompatibilityText(release());
    expect(compatible).toContain("macOS（aarch64）DMG");
    expect(compatible).toContain("auronex-remote-access-studio_0.2.0_aarch64.dmg");
    expect(compatible).toContain("不会自动下载或安装");

    const incompatible = platformCompatibilityText(
      release({ platformCompatible: false, assetName: null, platformLabel: "Windows（x86_64）MSI" }),
    );
    expect(incompatible).toContain("暂无可用官方安装包");
    expect(incompatible).toContain("不会自动下载或安装");
  });

  it("发布时间缺省为“未提供”，有值时原样展示", () => {
    expect(formatPublishedAt(null)).toBe("未提供");
    expect(formatPublishedAt("  ")).toBe("未提供");
    expect(formatPublishedAt("2026-12-20T10:00:00Z")).toBe("2026-12-20T10:00:00Z");
  });

  it("关于信息保留后端字段；空字段回退英文默认文案", () => {
    const normal = resolveAboutView(appInfo());
    expect(normal.name).toBe("Auronex Remote Access Studio");
    expect(normal.version).toBe("0.1.0");
    expect(normal.licensePending).toBe(false);
    expect(normal.license).toContain("Auronex Proprietary License");

    const fallback = resolveAboutView(
      appInfo({ name: "", version: " ", license: "", officialRepoUrl: "", officialReleasePage: "" }),
    );
    expect(fallback.name).toBe(ABOUT_FALLBACK_EN.name);
    expect(fallback.version).toBe("unknown");
    expect(fallback.license).toBe(ABOUT_FALLBACK_EN.license);
    expect(fallback.officialRepoUrl).toBe(ABOUT_FALLBACK_EN.repoUrl);
    expect(fallback.officialReleasePage).toBe(ABOUT_FALLBACK_EN.releasePage);
  });

  it("删除结果与备份元信息文案", () => {
    expect(
      describeDeleteResult({
        deleted: ["本地数据库（主机与分组）", "本地日志"],
        incomplete: false,
      }),
    ).toBe(
      "已删除：本地数据库（主机与分组）、本地日志。",
    );
    expect(describeDeleteResult({ deleted: [], incomplete: false })).toContain("未删除任何项");
    // 部分删除（M3 整改）：如实说明"部分删除"，不谎报全部成功或全部失败。
    const partial = describeDeleteResult({
      deleted: ["本地数据库（主机与分组）", "备份文件"],
      incomplete: true,
    });
    expect(partial).toContain("部分删除");
    expect(partial).toContain("本地数据库（主机与分组）");
    expect(partial).toContain("未能删除");
    expect(describeDeleteResult({ deleted: [], incomplete: true })).toContain("未能删除");
    expect(
      backupRowMeta({ name: "b.json", sizeBytes: 1024, createdAt: "2026-12-20T10:00:00Z" }),
    ).toBe("时间：2026-12-20T10:00:00Z · 大小：1.0 KB");
    expect(backupRowMeta({ name: "b.json", sizeBytes: 0, createdAt: null })).toContain("时间未知");
  });

  it("数据库完整性检查文案：ok/corrupt/unreadable/missing 均如实说明且不暗示自动重建（RT-11-16）", () => {
    const base = { exists: true, sizeBytes: 1024, detailCode: null };
    expect(describeDbIntegrity({ ...base, integrity: "ok" })).toContain("检查通过");
    const corrupt = describeDbIntegrity({ ...base, integrity: "corrupt", detailCode: "database_corrupt" });
    expect(corrupt).toContain("损坏");
    expect(corrupt).toContain("pre-restore");
    expect(corrupt).toContain("创建备份已暂停");
    expect(describeDbIntegrity({ ...base, integrity: "unreadable" })).toContain("无法以只读方式读取");
    expect(describeDbIntegrity({ exists: false, sizeBytes: null, integrity: "missing", detailCode: null })).toContain("不存在");
  });
});

describe("外部链接失败提示（RT-12-11）", () => {
  it("按稳定错误码给出简短中文提示，不回显 URL", () => {
    expect(describeExternalOpenError({ code: "url_not_allowed", message: "x" })).toContain("官方地址");
    expect(describeExternalOpenError({ code: "browser_launch_failed", message: "" })).toContain(
      "无法启动系统浏览器",
    );
    const generic = describeExternalOpenError({ code: "other", message: "" });
    expect(generic).toContain("打开外部链接失败");
    expect(generic).not.toContain("https://");
    expect(describeExternalOpenError(new Error("boom"))).toContain("打开外部链接失败");
  });
});

describe("字节大小格式化", () => {
  it("格式化边界与异常输入", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1023)).toBe("1023 B");
    expect(formatBytes(1024)).toBe("1.0 KB");
    expect(formatBytes(1_048_576)).toBe("1.0 MB");
    expect(formatBytes(-1)).toBe("未知大小");
    expect(formatBytes(Number.NaN)).toBe("未知大小");
  });
});

describe("阶段 9 UI 源码契约（静态检查）", () => {
  it("帮助页不提供日志面板/日志查看入口（RT-11-20）", () => {
    const help = read("src/pages/help/helpPage.ts");
    expect(help).not.toContain("openLogViewer");
    expect(help).not.toContain("inspectLogs");
    expect(help).not.toContain("clearLogs");
    expect(help).not.toContain("logViewer");
    expect(help).toContain("本页不提供日志面板");
    expect(help).toContain("dataRetentionPreview");
    expect(help).toContain("backupCreate");
    expect(help).toContain("backupList");
    expect(help).toContain("backupRestore");
    expect(help).toContain("checkForUpdate");
    expect(help).toContain("requestOpenExternal");
    expect(help).toContain("SHORTCUTS");
    expect(help).toContain("HELP_TOPICS");
    expect(help).toContain("UNINSTALL_GUIDE");
    expect(help).toContain("LICENSE_NOTE");
    expect(help).toContain("HELP_OFFLINE_NOTE");
  });

  it("帮助页提供只读数据库完整性检查入口（正常模式可达，RT-11-16/11-11）", () => {
    const source = read("src/pages/help/helpPage.ts");
    expect(source).toContain("recoveryInspectDb");
    expect(source).toContain("检查本地数据库");
    expect(source).toContain("#help-db-inspect");
    expect(source).toContain("只读执行 SQLite 完整性检查");
  });

  it("应用内第三方通知（RT-15-04）：关于页入口、命令封装与嵌入全文样式", () => {
    const help = read("src/pages/help/helpPage.ts");
    expect(help).toContain("thirdPartyNotices");
    expect(help).toContain("查看第三方通知");
    expect(help).toContain("#help-third-party-notices");
    expect(help).toContain("notices-text");
    expect(help).toContain("与仓库根 THIRD-PARTY-NOTICES.md 同源");
    expect(help).toContain("#help-notices-status");
    const app = read("src/services/tauri_api/app.ts");
    expect(app).toContain('invoke<ThirdPartyNotices>("third_party_notices")');
    const css = read("src/styles.css");
    expect(css).toContain(".notices-dialog");
    expect(css).toContain(".notices-text");
  });

  it("删除本地数据：先校验输入短语，再 window.confirm，最后才调用 deleteLocalData（RT-11-23）", () => {
    const help = read("src/pages/help/helpPage.ts");
    const confirmIndex = help.indexOf("window.confirm(DELETE_DATA_FINAL_CONFIRM)");
    const deleteIndex = help.indexOf("deleteLocalData(DELETE_DATA_PHRASE)");
    expect(confirmIndex).toBeGreaterThan(0);
    expect(deleteIndex).toBeGreaterThan(confirmIndex);
    const between = help.slice(confirmIndex, deleteIndex);
    expect(between).toContain("if (!confirmed)");
    expect(between).toContain("return;");
    // 按钮启用条件依赖输入短语（输入框监听 + 初始 disabled）。
    expect(help).toContain("isDeletePhraseConfirmed(input.value)");
    expect(help).toContain("disabled>删除本地数据</button>");
  });

  it("外部链接：先展示完整目标并确认，确认后才调用 openExternalUrl；不使用内嵌浏览器（RT-12-11）", () => {
    const source = read("src/pages/help/externalLink.ts");
    const confirmIndex = source.indexOf("await confirmExternalOpen(url)");
    const openIndex = source.lastIndexOf("await openExternalUrl(url)");
    expect(confirmIndex).toBeGreaterThan(0);
    expect(openIndex).toBeGreaterThan(confirmIndex);
    expect(source).toContain("确认打开外部链接");
    expect(source).toContain("用系统浏览器打开");
    expect(source).toContain("external-url");
    expect(source).not.toContain("window.open");
    expect(source).not.toContain("<iframe");
  });

  it("恢复面板：异常退出/未完成传输/数据库不可用入口与恢复回调（RT-11-14~16、RT-11-20）", () => {
    const panel = read("src/pages/recovery/recoveryPanel.ts");
    expect(panel).toContain("onDatabaseRecovered");
    expect(panel).toContain("openLogViewer");
    expect(panel).toContain("recoveryInspectDb");
    expect(panel).toContain("backupRestore");
    expect(panel).toContain("recoveryRetry");
    expect(panel).toContain("window.confirm");
    expect(panel).toContain("没有可用备份");
    expect(panel).toContain("数据库已恢复，正在重新加载");
    expect(panel).toContain("pre-restore");
    expect(panel).toContain("不完整文件已保留（.auronex-part）");
    expect(panel).toContain("SSH 会话不会恢复");
    // M2 整改：未完成传输文案按是否异常退出区分，不把正常退出的未完成任务误报为异常退出。
    expect(panel).toContain('this.startup?.abnormalExit != null ? "异常退出时" : "上次退出时"');
    expect(panel).toContain("上次退出时仍有未完成的 SFTP 传输");
    expect(panel).toContain("上传中断时远端可能残留 .auronex-part 临时文件");
  });

  it("日志查看器：清除前 window.confirm，说明不删除主机/数据库，空日志有固定文案（RT-11-20）", () => {
    const viewer = read("src/pages/recovery/logViewer.ts");
    const confirmIndex = viewer.indexOf("window.confirm(CLEAR_CONFIRM_TEXT)");
    const clearIndex = viewer.indexOf("await clearLogs()");
    expect(confirmIndex).toBeGreaterThan(0);
    expect(clearIndex).toBeGreaterThan(confirmIndex);
    expect(viewer).toContain("不会删除主机配置、数据库或备份");
    expect(viewer).toContain("暂无本地错误日志");
    expect(viewer).toContain("仅显示最近部分");
  });

  it("终端：复制走 classifyCopy（原样/无选择/大选择确认），错误状态才渲染日志入口（RT-09-01~03、RT-11-20）", () => {
    const page = read("src/pages/terminal/terminalPage.ts");
    expect(page).toContain('from "../../stores/clipboardPolicy"');
    expect(page).toContain("classifyCopy(terminal.getSelection())");
    expect(page).toContain("copyConfirmMessage(decision.chars, decision.lines)");
    expect(page).toContain("writeText(decision.text)");
    expect(page).toContain('this.reportStatus("已复制所选内容")');
    expect(page).toContain('this.reportError("复制失败")');
    expect(page).not.toContain("writeText(selection)");
    expect(page).toContain("openLogViewer");

    const reportStatusBody = page.match(/private reportStatus\(message: string\): void \{[\s\S]*?\n  \}/)?.[0] ?? "";
    expect(reportStatusBody).not.toContain("createLogLinkButton");
    const reportErrorBody = page.match(/private reportError\(message: string\): void \{[\s\S]*?\n  \}/)?.[0] ?? "";
    expect(reportErrorBody).not.toContain("createLogLinkButton");
    // 日志入口只在错误/断开状态的渲染函数中创建（正常状态不显示）。
    const renderStatusBody = page.match(/private renderStatusArea\(\): void \{[\s\S]*?\n  \}/)?.[0] ?? "";
    expect(renderStatusBody).toContain("createLogLinkButton()");
    // 连接/认证失败提示处同样提供日志入口（仅失败分支）。
    expect(page).toContain("box.replaceChildren(message, createLogLinkButton())");
  });

  it("SFTP：仅 reportError 渲染日志入口，reportStatus 不渲染（RT-11-20）", () => {
    const page = read("src/pages/sftp/sftpPage.ts");
    expect(page).toContain('from "../recovery/logViewer"');
    expect(page).toContain("openLogViewer");
    const statusBody = page.match(/private reportStatus\(message: string\): void \{[\s\S]*?\n  \}/)?.[0] ?? "";
    expect(statusBody).not.toContain("createLogLinkButton");
    expect(statusBody).not.toContain("openLogViewer");
    const errorBody = page.match(/private reportError\(message: string\): void \{[\s\S]*?\n  \}/)?.[0] ?? "";
    expect(errorBody).not.toContain("createLogLinkButton");
    const renderStatusBody = page.match(/private renderStatusArea\(\): void \{[\s\S]*?\n  \}/)?.[0] ?? "";
    expect(renderStatusBody).toContain("bar.replaceChildren(span, createLogLinkButton())");
  });

  it("复验整改契约：跨页面结果提示、导航状态、资源释放与空白选区保护（R1/R6/R7/R9）", () => {
    const help = read("src/pages/help/helpPage.ts");
    // R1：删除/恢复结果在页面切回主机列表后仍可见（跨页面 toast）。
    expect(help).toContain('showToast(message, result.incomplete ? "error" : "info", 9000)');
    expect(help).toContain('showToast(message, "info", 9000)');
    const panel = read("src/pages/recovery/recoveryPanel.ts");
    expect(panel).toContain('showToast(message, "info", 9000)');
    // R6/R9：三栏组件在重建/退出时统一释放监听、终端运行时与页面实例。
    const main = read("src/main.ts");
    expect(main).toContain("new HostSidebar");
    expect(main).toContain("new TerminalPage");
    expect(main).toContain("new SftpSidebar");
    expect(main).toContain("terminal?.dispose()");
    expect(main).toContain("sidebar?.dispose()");
    expect(main).toContain("sftp?.dispose()");
    expect(main).not.toContain("currentView");
    // L7：存在选区但读取为空时提示并消费按键，不误发 ^C；L2：ResizeObserver 断开。
    const terminal = read("src/pages/terminal/terminalPage.ts");
    expect(terminal).toContain("terminal.hasSelection()");
    expect(terminal).toContain("所选内容为空或仅含空白，未复制");
    expect(terminal).toContain("resizeObserver?.disconnect()");
  });

  it("样式包含主题变量、焦点可见、减少动效、高对比度与窄屏规则", () => {
    const css = read("src/styles.css");
    expect(css).toContain(":root {");
    expect(css).toContain('html[data-theme="dark"]');
    expect(css).toContain(":focus-visible");
    expect(css).toContain("prefers-reduced-motion: reduce");
    expect(css).toContain("forced-colors: active");
    expect(css).toContain("max-width: 720px");
    for (const selector of [
      ".app-header",
      ".app-nav",
      ".help-page",
      ".recovery-panel",
      ".modal-backdrop",
      ".log-viewer",
      ".external-url",
    ]) {
      expect(css).toContain(selector);
    }
    // 不保留仅按系统媒体查询硬编码的错误色，避免与 data-theme 冲突。
    expect(css).not.toContain("@media (prefers-color-scheme: dark)");
  });

  it("阶段 9 UI 模块不直接使用 invoke/listen，也不访问网络 API", () => {
    const files = [
      "src/pages/help/helpPage.ts",
      "src/pages/help/externalLink.ts",
      "src/pages/recovery/recoveryPanel.ts",
      "src/pages/recovery/logViewer.ts",
      "src/pages/recovery/ui.ts",
    ];
    for (const file of files) {
      const text = read(file);
      expect(text).not.toMatch(/(?<![\w.])\b(invoke|listen)\s*[<(]/);
      expect(text).not.toMatch(/\bfetch\s*\(/);
      expect(text).not.toContain("window.open");
    }
  });
});
