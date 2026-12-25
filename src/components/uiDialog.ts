//! 应用内统一模态对话框（输入/确认），替代原生 window.prompt/confirm 以获得
//! 一致的桌面工具观感与键盘可访问性。所有文本用 textContent 写入，防 XSS。

export interface PromptOptions {
  title: string;
  label?: string;
  hint?: string;
  initial?: string;
  placeholder?: string;
  /** 密码输入（掩码显示；不保留初始值）。 */
  password?: boolean;
  confirmLabel?: string;
  cancelLabel?: string;
  maxLength?: number;
  /** 返回错误文案表示校验失败（不关闭对话框）；返回 null 表示通过。 */
  validate?: (value: string) => string | null;
}

export interface ConfirmOptions {
  title: string;
  message: string;
  detail?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

function createDialog(className: string): HTMLDialogElement {
  const dialog = document.createElement("dialog");
  dialog.className = `ui-dialog ${className}`;
  document.body.append(dialog);
  return dialog;
}

function cleanup(dialog: HTMLDialogElement): void {
  if (dialog.open) dialog.close();
  dialog.remove();
}

/** 文本输入对话框：返回 trim 后的文本；取消/Esc 返回 null。 */
export function promptText(options: PromptOptions): Promise<string | null> {
  return new Promise((resolve) => {
    const dialog = createDialog("ui-prompt-dialog");
    const form = document.createElement("form");
    form.method = "dialog";
    form.className = "ui-dialog-form";

    const heading = document.createElement("h3");
    heading.className = "ui-dialog-title";
    heading.textContent = options.title;

    const label = document.createElement("label");
    label.className = "ui-dialog-label";
    const labelText = document.createElement("span");
    labelText.textContent = options.label ?? "名称";
    const input = document.createElement("input");
    input.type = options.password ? "password" : "text";
    input.className = "ui-dialog-input";
    input.value = options.password ? "" : (options.initial ?? "");
    input.placeholder = options.placeholder ?? "";
    if (options.maxLength) input.maxLength = options.maxLength;
    input.autocomplete = "off";
    input.spellcheck = false;
    label.append(labelText, input);

    const error = document.createElement("p");
    error.className = "ui-dialog-error";
    error.setAttribute("role", "alert");
    error.textContent = options.validate ? "" : (options.hint ?? "");
    if (options.hint && options.validate) {
      const hint = document.createElement("p");
      hint.className = "ui-dialog-hint";
      hint.textContent = options.hint;
      label.after(hint);
    }

    const menu = document.createElement("menu");
    menu.className = "ui-dialog-actions";
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.className = "btn btn-ghost";
    cancel.textContent = options.cancelLabel ?? "取消";
    const confirm = document.createElement("button");
    confirm.type = "submit";
    confirm.className = "btn btn-primary";
    confirm.textContent = options.confirmLabel ?? "确定";
    menu.append(cancel, confirm);

    form.append(heading, label, error, menu);
    dialog.append(form);

    let settled = false;
    const finish = (value: string | null): void => {
      if (settled) return;
      settled = true;
      cleanup(dialog);
      resolve(value);
    };

    cancel.addEventListener("click", () => finish(null));
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      finish(null);
    });
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      const value = input.value.trim();
      if (options.validate) {
        const message = options.validate(value);
        if (message) {
          error.textContent = message;
          input.focus();
          input.select();
          return;
        }
      } else if (!value) {
        error.textContent = "内容不能为空";
        input.focus();
        return;
      }
      finish(value);
    });

    dialog.showModal();
    input.focus();
    input.select();
  });
}

/** 确认对话框：确认返回 true；取消/Esc/点遮罩返回 false。 */
export function confirmAction(options: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => {
    const dialog = createDialog("ui-confirm-dialog");
    const form = document.createElement("form");
    form.method = "dialog";
    form.className = "ui-dialog-form";

    const heading = document.createElement("h3");
    heading.className = "ui-dialog-title";
    heading.textContent = options.title;

    const message = document.createElement("p");
    message.className = "ui-dialog-message";
    message.textContent = options.message;

    form.append(heading, message);
    if (options.detail) {
      const detail = document.createElement("p");
      detail.className = "ui-dialog-detail";
      detail.textContent = options.detail;
      form.append(detail);
    }

    const menu = document.createElement("menu");
    menu.className = "ui-dialog-actions";
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.className = "btn btn-ghost";
    cancel.textContent = options.cancelLabel ?? "取消";
    const confirm = document.createElement("button");
    confirm.type = "button";
    confirm.className = options.danger ? "btn btn-danger" : "btn btn-primary";
    confirm.textContent = options.confirmLabel ?? "确定";
    menu.append(cancel, confirm);
    form.append(menu);
    dialog.append(form);

    let settled = false;
    const finish = (value: boolean): void => {
      if (settled) return;
      settled = true;
      cleanup(dialog);
      resolve(value);
    };
    cancel.addEventListener("click", () => finish(false));
    confirm.addEventListener("click", () => finish(true));
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      finish(false);
    });
    dialog.addEventListener("click", (event) => {
      if (event.target === dialog) finish(false);
    });

    dialog.showModal();
    cancel.focus();
  });
}
