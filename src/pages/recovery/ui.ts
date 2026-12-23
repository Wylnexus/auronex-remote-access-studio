//! 阶段 9 共享 UI 基础件（帮助/恢复/日志查看复用）：模态框、短暂提示与格式化辅助。
//!
//! - 模态框基于原生 `<dialog>` + `showModal()`，自带焦点约束与 Esc 取消；
//! - `title` 通过 `aria-labelledby` 关联，焦点可见与高对比度由 `styles.css` 负责；
//! - 动态内容一律用 DOM 的 `textContent` 构造，避免把外部字符串当 HTML 注入；
//! - 本模块不访问 Tauri IPC，不包含任何业务命令。

/** 从错误对象中提取稳定错误码（无则返回空串，不暴露堆栈/路径）。 */
export function errorCodeOf(value: unknown): string {
  if (typeof value === "object" && value !== null && "code" in value) {
    const code = (value as { code?: unknown }).code;
    if (typeof code === "string") return code;
  }
  return "";
}

/** 一个模态动作按钮。`onClick` 返回 `false` 时保持对话框打开（如校验失败）。 */
export interface ModalAction {
  label: string;
  kind?: "primary" | "danger" | "default";
  /** 初始焦点落在此按钮上；确认类对话框应聚焦“取消”。 */
  autofocus?: boolean;
  onClick?: () => void | boolean | Promise<void | boolean>;
}

export interface ModalOptions {
  title: string;
  /**
   * 节点优先（动态内容用 textContent 构造）；字符串按静态 HTML 模板处理，
   * 调用方必须保证已转义或为常量模板。
   */
  content: Node | string;
  actions: ModalAction[];
  /** 对话框关闭（按钮、Esc、点击遮罩或 `handle.close()`）时调用一次。 */
  onClose?: () => void;
  wide?: boolean;
  /** 初始焦点选择器；缺省聚焦 `autofocus` 动作，再退回第一个动作按钮。 */
  initialFocus?: string;
}

export interface ModalHandle {
  close(): void;
  isOpen(): boolean;
  element: HTMLDialogElement;
  body: HTMLElement;
  actions: HTMLElement;
}

let modalSeq = 0;

/** 打开一个模态对话框并加入 DOM（顶层显示）；返回句柄供调用方关闭。 */
export function openModal(options: ModalOptions): ModalHandle {
  const dialog = document.createElement("dialog");
  dialog.className = `app-modal${options.wide ? " app-modal-wide" : ""}`;
  dialog.setAttribute("aria-modal", "true");
  const titleId = `app-modal-title-${++modalSeq}`;
  dialog.setAttribute("aria-labelledby", titleId);

  const inner = document.createElement("div");
  inner.className = "app-modal-inner";

  const header = document.createElement("header");
  header.className = "app-modal-header";
  const title = document.createElement("h2");
  title.className = "app-modal-title";
  title.id = titleId;
  title.textContent = options.title;
  header.append(title);

  const body = document.createElement("div");
  body.className = "app-modal-body";
  if (typeof options.content === "string") {
    body.innerHTML = options.content;
  } else {
    body.append(options.content);
  }

  const actions = document.createElement("div");
  actions.className = "app-modal-actions";

  let closed = false;
  let busy = false;

  const finish = (): void => {
    if (closed) return;
    closed = true;
    if (dialog.open) dialog.close();
    dialog.remove();
    options.onClose?.();
  };

  const handle: ModalHandle = {
    close: finish,
    isOpen: () => !closed,
    element: dialog,
    body,
    actions,
  };

  for (const action of options.actions) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = `app-modal-action app-modal-action-${action.kind ?? "default"}`;
    button.textContent = action.label;
    if (action.autofocus) button.dataset.autofocus = "true";
    button.addEventListener("click", () => {
      if (closed || busy) return;
      if (!action.onClick) {
        finish();
        return;
      }
      let result: void | boolean | Promise<void | boolean>;
      try {
        result = action.onClick();
      } catch {
        return;
      }
      if (result !== null && typeof result === "object" && typeof result.then === "function") {
        busy = true;
        button.disabled = true;
        void result
          .then((keepOpen) => {
            busy = false;
            button.disabled = false;
            if (keepOpen !== false) finish();
          })
          .catch(() => {
            busy = false;
            button.disabled = false;
          });
        return;
      }
      if (result !== false) finish();
    });
    actions.append(button);
  }

  inner.append(header, body, actions);
  dialog.append(inner);

  // 点击遮罩等价于取消；内容区点击不关闭。
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) finish();
  });
  // Esc：原生 cancel 事件；阻止默认后统一走 finish，保证 onClose 只触发一次。
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    finish();
  });

  document.body.append(dialog);
  dialog.showModal();

  const focusTarget =
    (options.initialFocus ? dialog.querySelector<HTMLElement>(options.initialFocus) : null) ??
    dialog.querySelector<HTMLElement>("[data-autofocus]") ??
    actions.querySelector<HTMLElement>("button") ??
    body.querySelector<HTMLElement>("button, input, select, textarea, [tabindex]") ??
    dialog;
  focusTarget.focus();

  return handle;
}

export type ToastKind = "info" | "error";

/** 展示短暂提示（aria-live 播报）；错误类使用 `role="alert"`。 */
export function showToast(message: string, kind: ToastKind = "info", timeoutMs = 6000): void {
  let region = document.getElementById("app-toast-region");
  if (!region) {
    region = document.createElement("div");
    region.id = "app-toast-region";
    region.className = "app-toast-region";
    document.body.append(region);
  }
  const toast = document.createElement("p");
  toast.className = `app-toast app-toast-${kind}`;
  toast.setAttribute("role", kind === "error" ? "alert" : "status");
  toast.setAttribute("aria-live", kind === "error" ? "assertive" : "polite");
  toast.textContent = message;
  region.append(toast);
  window.setTimeout(
    () => {
      toast.remove();
      if (region && region.childElementCount === 0) region.remove();
    },
    Math.max(1000, timeoutMs),
  );
}

/** 创建元素并设置类名与纯文本（默认 textContent，不解析 HTML）。 */
export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

/** HTML 转义（仅用于必须拼接静态模板的极少数位置）。 */
export function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) => {
    switch (char) {
      case "&":
        return "&amp;";
      case "<":
        return "&lt;";
      case ">":
        return "&gt;";
      case '"':
        return "&quot;";
      default:
        return "&#39;";
    }
  });
}

/** 人类可读的字节大小（非负有限数；异常输入返回“未知大小”）。 */
export function formatBytes(bytes: number): string {
  if (typeof bytes !== "number" || !Number.isFinite(bytes) || bytes < 0) return "未知大小";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(1)} ${units[unit]}`;
}

/**
 * 把后端 `AppCommandError`（`{ code, message }`）转成简短中文原因。
 * 优先使用后端已给出的安全短消息；否则用调用方兜底并附稳定错误码。
 */
export function describeAppError(value: unknown, fallback: string): string {
  if (typeof value === "object" && value !== null) {
    const error = value as { code?: unknown; message?: unknown };
    if (typeof error.message === "string" && error.message.trim().length > 0) {
      return error.message.trim();
    }
    if (typeof error.code === "string" && error.code.length > 0) {
      return `${fallback}（${error.code}）`;
    }
  }
  if (typeof value === "string" && value.trim().length > 0) return value.trim();
  return fallback;
}
