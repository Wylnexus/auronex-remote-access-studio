//! 右上角通知框（如 SFTP 上传结果）：多条堆叠、自动消失、可手动关闭。
//! 纯 DOM，无 IPC；文案由调用方提供，不包含密码/秘密。

export type NoticeKind = "info" | "error";

const DEFAULT_TIMEOUT_MS = 5000;

function ensureRegion(): HTMLElement {
  let region = document.getElementById("app-notice-region");
  if (!region) {
    region = document.createElement("div");
    region.id = "app-notice-region";
    region.className = "app-notice-region";
    region.setAttribute("aria-live", "polite");
    document.body.append(region);
  }
  return region;
}

/** 在应用窗口右上角显示一条通知；超时或点击 × 后移除。 */
export function showTopRightNotice(
  message: string,
  kind: NoticeKind = "info",
  timeoutMs = DEFAULT_TIMEOUT_MS,
): void {
  const region = ensureRegion();
  const notice = document.createElement("div");
  notice.className = `app-notice app-notice-${kind}`;
  notice.setAttribute("role", kind === "error" ? "alert" : "status");
  notice.setAttribute("aria-live", kind === "error" ? "assertive" : "polite");

  const text = document.createElement("span");
  text.className = "app-notice-text";
  text.textContent = message;

  const close = document.createElement("button");
  close.type = "button";
  close.className = "app-notice-close";
  close.setAttribute("aria-label", "关闭通知");
  close.textContent = "×";

  let removed = false;
  const remove = (): void => {
    if (removed) return;
    removed = true;
    notice.remove();
    if (region.childElementCount === 0) region.remove();
  };
  close.addEventListener("click", remove);
  notice.append(text, close);
  region.append(notice);
  window.setTimeout(remove, Math.max(1000, timeoutMs));
}
