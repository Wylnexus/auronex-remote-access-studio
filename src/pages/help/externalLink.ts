//! 外部链接确认流程（PRD §12 / RT-12-11）。
//!
//! 任何外部链接都必须先展示**完整目标 URL** 并取得用户明确确认，之后才调用
//! `app.ts` 的 `openExternalUrl`（后端再次按官方白名单校验并交给系统浏览器）。
//! 不使用内嵌浏览器、不自动打开链接；取消、Esc 或点击遮罩都不调用系统浏览器。

import { openExternalUrl } from "../../services/tauri_api/app";
import { el, errorCodeOf, openModal, showToast } from "../recovery/ui";

/** 把打开外部链接失败的错误映射为简短中文提示（不包含 URL 或后端细节）。 */
export function describeExternalOpenError(value: unknown): string {
  switch (errorCodeOf(value)) {
    case "url_not_allowed":
      return "该链接不是允许打开的官方地址，未打开系统浏览器。";
    case "browser_launch_failed":
      return "无法启动系统浏览器，请稍后重试。";
    default:
      return "打开外部链接失败，请稍后重试";
  }
}

/**
 * 展示外部链接确认对话框：完整目标 URL + “取消 / 用系统浏览器打开”。
 * 仅返回用户的决定（true = 确认打开），不在此函数内调用系统浏览器；
 * Esc、点击遮罩或“取消”均返回 false。
 */
export function confirmExternalOpen(url: string): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    let settled = false;
    const settle = (value: boolean): void => {
      if (settled) return;
      settled = true;
      resolve(value);
    };

    const content = el("div", "external-link-confirm");
    content.append(
      el("p", undefined, "即将使用系统默认浏览器打开以下外部链接。请先核对完整目标地址："),
    );
    const target = el("code", "external-url", url);
    // 完整目标可查看、可选中复制：不截断、不省略。
    target.setAttribute("aria-label", `目标地址：${url}`);
    content.append(target);
    content.append(
      el(
        "p",
        "help-hint",
        "不会在应用内嵌页面中打开；仅允许官方 GitHub 仓库与发布页地址，后端会再次校验白名单。",
      ),
    );

    openModal({
      title: "确认打开外部链接",
      content,
      actions: [
        {
          label: "取消",
          kind: "default",
          autofocus: true,
          onClick: () => {
            settle(false);
          },
        },
        {
          label: "用系统浏览器打开",
          kind: "primary",
          onClick: () => {
            settle(true);
          },
        },
      ],
      onClose: () => settle(false),
    });
  });
}

/**
 * 完整外部链接流程：展示完整目标 → 用户确认 → `openExternalUrl(url)`。
 * 成功返回 true；取消、失败（给出简短提示）返回 false。不自动重试。
 */
export async function requestOpenExternal(url: string): Promise<boolean> {
  const confirmed = await confirmExternalOpen(url);
  if (!confirmed) return false;
  try {
    await openExternalUrl(url);
    return true;
  } catch (value) {
    showToast(describeExternalOpenError(value), "error");
    return false;
  }
}
