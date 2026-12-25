//! 新建/编辑主机的模态表单（左侧导航“新建 SSH 主机 / 编辑”入口）。
//! 字段：名称、地址（IP/主机名）、端口、用户名、分组、标签、收藏。
//! 复用 `stores/hostForm.ts` 的校验与错误映射；分组下拉支持“＋ 新建分组…”。

import { icon } from "../../components/icons";
import { promptText } from "../../components/uiDialog";
import { createHost, updateHost, type GroupView, type HostView } from "../../services/tauri_api/hosts";
import {
  buildHostInput,
  describeHostSaveError,
  makeHostId,
  valuesFromHost,
} from "../../stores/hostForm";

export interface HostFormDialogOptions {
  host: HostView | null;
  groups: GroupView[];
  initialGroupId?: string | null;
  /** 弹出分组名称输入并创建分组；返回新分组或 null（取消/失败）。 */
  createGroup: (name: string) => Promise<GroupView | null>;
  /** 保存成功回调（创建时 host 为新主机；编辑时为更新后主机）。 */
  onSaved: (host: HostView, created: boolean) => Promise<void> | void;
}

export function openHostFormDialog(options: HostFormDialogOptions): void {
  const editing = options.host !== null;
  const initialValues = valuesFromHost(options.host);
  let selectedGroupId: string | null =
    editing ? options.host!.groupId : (options.initialGroupId ?? null);
  let groups = [...options.groups];

  const dialog = document.createElement("dialog");
  dialog.className = "ui-dialog host-form-dialog";
  dialog.innerHTML = `
    <form class="ui-dialog-form host-form" novalidate>
      <header class="ui-dialog-head">
        <h3 class="ui-dialog-title">${editing ? "编辑主机" : "新建 SSH 主机"}</h3>
        <button type="button" class="icon-btn" data-action="close" aria-label="关闭">${icon("close", 16)}</button>
      </header>
      <div class="host-form-grid">
        <label class="field field-span-2">
          <span>名称</span>
          <input id="host-form-name" type="text" autocomplete="off" maxlength="255" placeholder="例如：生产 Web" value="${escapeAttr(initialValues.name)}" />
        </label>
        <label class="field field-span-2">
          <span>地址（IP 或主机名）</span>
          <input id="host-form-address" type="text" autocomplete="off" spellcheck="false" maxlength="255" placeholder="例如：10.10.10.10 或 server.example.com" value="${escapeAttr(initialValues.address)}" />
        </label>
        <label class="field">
          <span>端口</span>
          <input id="host-form-port" type="number" inputmode="numeric" min="1" max="65535" step="1" value="${escapeAttr(initialValues.port)}" />
        </label>
        <label class="field">
          <span>用户名</span>
          <input id="host-form-username" type="text" autocomplete="off" spellcheck="false" maxlength="255" placeholder="例如：root" value="${escapeAttr(initialValues.username)}" />
        </label>
        <label class="field field-span-2">
          <span>分组</span>
          <select id="host-form-group"></select>
        </label>
        <label class="field field-span-2">
          <span>标签（可选，逗号分隔）</span>
          <input id="host-form-tags" type="text" autocomplete="off" placeholder="例如：prod, web" value="${escapeAttr(initialValues.tags)}" />
        </label>
        <label class="checkbox-row field-span-2">
          <input id="host-form-favorite" type="checkbox" ${initialValues.favorite ? "checked" : ""} />
          <span>收藏该主机（固定在左侧“收藏”分组）</span>
        </label>
      </div>
      <p class="ui-dialog-error" id="host-form-error" role="alert"></p>
      <footer class="ui-dialog-actions">
        <button type="button" class="btn btn-ghost" data-action="close">取消</button>
        <button type="submit" class="btn btn-primary" id="host-form-submit">${editing ? "保存修改" : "创建主机"}</button>
      </footer>
    </form>`;

  const q = <T extends Element>(selector: string): T =>
    dialog.querySelector<T>(selector) as T;
  const groupSelect = q<HTMLSelectElement>("#host-form-group");
  const errorEl = q<HTMLElement>("#host-form-error");
  const submit = q<HTMLButtonElement>("#host-form-submit");

  const renderGroupOptions = (): void => {
    const optionsHtml = [
      `<option value="">未分组</option>`,
      ...groups.map(
        (group) =>
          `<option value="${escapeAttr(group.id)}">${escapeHtml(group.name)}</option>`,
      ),
      `<option value="__new__">＋ 新建分组…</option>`,
    ].join("");
    groupSelect.innerHTML = optionsHtml;
    if (selectedGroupId && groups.some((group) => group.id === selectedGroupId)) {
      groupSelect.value = selectedGroupId;
    } else {
      groupSelect.value = "";
      selectedGroupId = null;
    }
  };
  renderGroupOptions();

  groupSelect.addEventListener("change", () => {
    if (groupSelect.value !== "__new__") {
      selectedGroupId = groupSelect.value || null;
      return;
    }
    // 需要异步创建分组：先恢复原选择，避免停留在“新建”项。
    groupSelect.value = selectedGroupId ?? "";
    void (async () => {
      const raw = await promptText({
        title: "新建分组",
        label: "分组名称",
        placeholder: "例如：开发环境、生产环境",
        confirmLabel: "创建分组",
        maxLength: 255,
        validate: (value) =>
          value.length > 255 ? "分组名称不能超过 255 个字符" : null,
      });
      if (raw === null) return;
      const created = await options.createGroup(raw);
      if (!created) return;
      if (!groups.some((group) => group.id === created.id)) groups = [...groups, created];
      groups.sort((a, b) => a.name.localeCompare(b.name, "zh-CN"));
      selectedGroupId = created.id;
      renderGroupOptions();
    })();
  });

  const close = (): void => {
    if (dialog.open) dialog.close();
    dialog.remove();
  };
  dialog.querySelectorAll<HTMLButtonElement>('[data-action="close"]').forEach((button) => {
    button.addEventListener("click", close);
  });
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    close();
  });
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog && !submit.disabled) close();
  });

  q<HTMLFormElement>(".host-form").addEventListener("submit", (event) => {
    event.preventDefault();
    const values = {
      name: q<HTMLInputElement>("#host-form-name").value,
      address: q<HTMLInputElement>("#host-form-address").value,
      port: q<HTMLInputElement>("#host-form-port").value,
      username: q<HTMLInputElement>("#host-form-username").value,
      groupId: selectedGroupId,
      tags: q<HTMLInputElement>("#host-form-tags").value,
      favorite: q<HTMLInputElement>("#host-form-favorite").checked,
    };
    const result = buildHostInput(options.host, values, makeHostId);
    if (!result.ok) {
      errorEl.textContent = result.message;
      q<HTMLInputElement>(`#host-form-${result.field}`)?.focus();
      return;
    }
    errorEl.textContent = "";
    submit.disabled = true;
    submit.textContent = editing ? "保存中…" : "创建中…";
    void (async () => {
      try {
        const saved = options.host
          ? await updateHost(result.input, options.host.updatedAt)
          : await createHost(result.input);
        close();
        await options.onSaved(saved, !editing);
      } catch (error) {
        errorEl.textContent = describeHostSaveError(error);
        submit.disabled = false;
        submit.textContent = editing ? "保存修改" : "创建主机";
      }
    })();
  });

  document.body.append(dialog);
  dialog.showModal();
  q<HTMLInputElement>("#host-form-name").focus();
}

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[char] ?? char,
  );
}

function escapeAttr(value: string): string {
  return escapeHtml(value);
}
