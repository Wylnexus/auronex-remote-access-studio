//! 本地错误日志查看器（PRD §11 / RT-11-20）。
//!
//! 约束：
//! - 仅从错误提示、异常退出提示、恢复面板入口调用，**不放进常规导航**，
//!   也不提供独立的通用日志面板；
//! - 只读展示 `inspectLogs()` 返回的白名单字段行（等宽、可滚动）；截断时明确提示
//!   仅显示最近部分；
//! - “清除日志”必须先经 `window.confirm` 确认；只清除本地日志文件，
//!   **不删除主机配置、数据库或备份**；
//! - 无日志时显示“暂无本地错误日志”；“关闭”按钮或 Esc 关闭。

import { clearLogs, inspectLogs, type LogView } from "../../services/tauri_api/app";
import { describeAppError, el, formatBytes, openModal } from "./ui";

const LOG_EMPTY_TEXT = "暂无本地错误日志";
const LOG_LOADING_TEXT = "正在读取本地日志…";
const CLEAR_CONFIRM_TEXT =
  "确认清除本地错误日志？此操作只清除本地日志，不会删除主机配置、数据库或备份，且不可恢复。";

/** 把日志视图渲染为纯文本（只读、原样保留换行）；空视图显示固定文案。 */
export function formatLogViewContent(view: Pick<LogView, "lines">): string {
  return view.lines.length > 0 ? view.lines.join("\n") : LOG_EMPTY_TEXT;
}

/** 日志视图状态说明：截断提示、行数与日志总大小。 */
export function describeLogView(view: Pick<LogView, "lines" | "truncated" | "totalBytes">): string {
  if (view.lines.length === 0) return "";
  const total = `本地日志文件约 ${formatBytes(view.totalBytes)}`;
  if (view.truncated) {
    return `日志较多，仅显示最近部分（最多约 64 KiB / 300 行）；${total}。`;
  }
  return `共 ${view.lines.length} 行；${total}。`;
}

/** 打开本地错误日志模态框；返回的 Promise 在读取流程启动后即完成（关闭由用户操作）。 */
export async function openLogViewer(): Promise<void> {
  const content = el("div", "log-viewer");
  content.append(
    el(
      "p",
      "log-viewer-note",
      "日志仅保存在本机，只包含白名单字段；清除日志不会删除主机配置、数据库或备份。",
    ),
  );
  const pre = el("pre", "log-viewer-lines", LOG_LOADING_TEXT);
  pre.tabIndex = 0;
  pre.setAttribute("role", "log");
  pre.setAttribute("aria-label", "本地错误日志内容");
  const status = el("p", "log-viewer-status");
  status.setAttribute("role", "status");
  status.setAttribute("aria-live", "polite");
  content.append(pre, status);

  const renderView = (view: LogView): void => {
    pre.textContent = formatLogViewContent(view);
    status.textContent = describeLogView(view);
  };

  const refresh = async (): Promise<void> => {
    try {
      const view = await inspectLogs();
      renderView(view);
    } catch (value) {
      pre.textContent = "无法读取本地错误日志。";
      status.textContent = `读取本地错误日志失败：${describeAppError(value, "请稍后重试")}`;
    }
  };

  openModal({
    title: "本地错误日志",
    content,
    wide: true,
    actions: [
      {
        label: "清除日志",
        kind: "danger",
        onClick: async () => {
          const confirmed = window.confirm(CLEAR_CONFIRM_TEXT);
          if (!confirmed) {
            status.textContent = "已取消清除日志；本地日志保持不变。";
            return false;
          }
          try {
            const removed = await clearLogs();
            await refresh();
            status.textContent =
              removed > 0
                ? `已清除本地日志（${removed} 个文件）；主机配置、数据库与备份未受影响。`
                : "没有需要清除的本地日志文件。";
          } catch (value) {
            status.textContent = `清除日志失败：${describeAppError(value, "请稍后重试")}`;
          }
          // 清除后保持窗口打开并显示“暂无本地错误日志”，方便确认结果。
          return false;
        },
      },
      { label: "关闭", kind: "primary", autofocus: true },
    ],
    initialFocus: ".app-modal-action-primary",
  });

  await refresh();
}
