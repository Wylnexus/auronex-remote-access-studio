//! 主机表单的纯逻辑（新建/编辑/复制）：不触碰 DOM 与 IPC，便于单测。
//!
//! 校验与后端 `Host::validate` / SQLite CHECK 保持一致：
//! - name / address / username 非空且 ≤255 字符；id ≤64；
//! - port 为 1–65535 的整数；
//! - tags 以 JSON 字符串数组保存，长度 ≤4096；输入框用逗号分隔（中英文逗号均可），
//!   自动去空白、去重、丢弃空项；不静默改变用户输入的标签内容（仅 trim 与去重）。
//! - 编辑时保留原 id / groupId / 收藏状态（表单可改收藏）；新建时生成新 id 与
//!   `groupId=null`；复制时生成新 id 并清空历史（由后端 `copy_host` 保证）。

import type { HostInput, HostView } from "../services/tauri_api/hosts";

export const MAX_NAME_LEN = 255;
export const MAX_ADDRESS_LEN = 255;
export const MAX_USERNAME_LEN = 255;
export const MAX_TAGS_JSON_LEN = 4_096;

export interface HostFormValues {
  name: string;
  address: string;
  port: string;
  username: string;
  /** 所属分组 id；null 表示未分组。 */
  groupId: string | null;
  /** 逗号分隔的标签文本（可中英文逗号）。 */
  tags: string;
  favorite: boolean;
}

export type HostFormField = "name" | "address" | "port" | "username" | "tags";

export type HostFormResult =
  | { ok: true; input: HostInput }
  | { ok: false; field: HostFormField; message: string };

/** 生成主机 id（≤64 字符）；优先使用 Web Crypto 的 `randomUUID`。 */
export function makeHostId(): string {
  const cryptoApi = (globalThis as { crypto?: { randomUUID?: () => string } }).crypto;
  if (cryptoApi && typeof cryptoApi.randomUUID === "function") {
    return `h-${cryptoApi.randomUUID()}`;
  }
  return `h-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

/** 把库中的 tags_json 解析为标签数组；容错旧式逗号分隔字符串。 */
export function tagsFromJson(tagsJson: string): string[] {
  if (!tagsJson || !tagsJson.trim()) return [];
  try {
    const parsed: unknown = JSON.parse(tagsJson);
    if (Array.isArray(parsed)) {
      return parsed
        .filter((item): item is string => typeof item === "string")
        .map((item) => item.trim())
        .filter((item) => item.length > 0);
    }
  } catch {
    // 旧数据可能不是 JSON：按逗号分隔兜底，不丢标签。
  }
  return parseTagsInput(tagsJson);
}

/** 把标签数组序列化为后端存储格式。 */
export function tagsToJson(tags: string[]): string {
  return JSON.stringify(tags);
}

/** 解析逗号分隔的标签输入（支持中英文逗号）：trim、去空、保持顺序去重。 */
export function parseTagsInput(raw: string): string[] {
  const seen = new Set<string>();
  const tags: string[] = [];
  for (const part of raw.split(/[,，]/)) {
    const tag = part.trim();
    if (!tag || seen.has(tag)) continue;
    seen.add(tag);
    tags.push(tag);
  }
  return tags;
}

/** 编辑表单回填：标签显示为逗号分隔文本。 */
export function formatTagsForInput(tagsJson: string): string {
  return tagsFromJson(tagsJson).join(", ");
}

/** 由主机视图生成表单初始值；新建时给出默认端口 22。 */
export function valuesFromHost(host: HostView | null): HostFormValues {
  if (!host) {
    return {
      name: "",
      address: "",
      port: "22",
      username: "root",
      groupId: null,
      tags: "",
      favorite: false,
    };
  }
  return {
    name: host.name,
    address: host.address,
    port: String(host.port),
    username: host.username,
    groupId: host.groupId,
    tags: formatTagsForInput(host.tagsJson),
    favorite: host.favorite,
  };
}

/** 复制主机的默认新名称（`<原名> 副本`，超长时截断原名称部分以满足 ≤255）。 */
export function defaultDuplicateName(name: string): string {
  const base = name.trim() || "主机";
  const suffix = " 副本";
  if (base.length + suffix.length <= MAX_NAME_LEN) return base + suffix;
  return base.slice(0, MAX_NAME_LEN - suffix.length) + suffix;
}

/** 校验复制时用户输入的新名称；返回 trim 后的名称或错误信息。 */
export function validateDuplicateName(
  raw: string,
): { ok: true; name: string } | { ok: false; message: string } {
  const name = raw.trim();
  if (!name) return { ok: false, message: "新名称不能为空" };
  if (name.length > MAX_NAME_LEN) {
    return { ok: false, message: `新名称不能超过 ${MAX_NAME_LEN} 个字符` };
  }
  return { ok: true, name };
}

/**
 * 把表单值转为后端 `HostInput`。`existing` 非空表示编辑：保留 id/groupId；
 * 为空表示新建：生成新 id 且 groupId 为 null。
 */
export function buildHostInput(
  existing: HostView | null,
  values: HostFormValues,
  idFactory: () => string = makeHostId,
): HostFormResult {
  const name = values.name.trim();
  if (!name) return { ok: false, field: "name", message: "请输入主机名称" };
  if (name.length > MAX_NAME_LEN) {
    return { ok: false, field: "name", message: `主机名称不能超过 ${MAX_NAME_LEN} 个字符` };
  }

  const address = values.address.trim();
  if (!address) return { ok: false, field: "address", message: "请输入主机地址（主机名或 IP）" };
  if (address.length > MAX_ADDRESS_LEN) {
    return { ok: false, field: "address", message: `主机地址不能超过 ${MAX_ADDRESS_LEN} 个字符` };
  }

  const portText = values.port.trim();
  if (!/^\d+$/.test(portText)) {
    return { ok: false, field: "port", message: "端口需为 1–65535 的整数" };
  }
  const port = Number(portText);
  if (!Number.isSafeInteger(port) || port < 1 || port > 65535) {
    return { ok: false, field: "port", message: "端口需为 1–65535 的整数" };
  }

  const username = values.username.trim();
  if (!username) return { ok: false, field: "username", message: "请输入用户名" };
  if (username.length > MAX_USERNAME_LEN) {
    return { ok: false, field: "username", message: `用户名不能超过 ${MAX_USERNAME_LEN} 个字符` };
  }

  const tagsJson = tagsToJson(parseTagsInput(values.tags));
  if (tagsJson.length > MAX_TAGS_JSON_LEN) {
    return { ok: false, field: "tags", message: "标签内容过长，请减少标签数量或长度" };
  }

  return {
    ok: true,
    input: {
      id: existing ? existing.id : idFactory(),
      name,
      groupId: values.groupId,
      address,
      port,
      username,
      tagsJson,
      favorite: values.favorite,
    },
  };
}

/** 把后端错误（字符串或 `{message}`）映射为表单可读提示。 */
export function describeHostSaveError(error: unknown): string {
  let raw = "";
  if (typeof error === "string") raw = error;
  else if (typeof error === "object" && error !== null) {
    const message = (error as { message?: unknown }).message;
    if (typeof message === "string") raw = message;
  }
  if (/concurrent modification|conflict/i.test(raw)) {
    return "该主机已被其他操作修改（并发冲突）。列表已刷新，请重新打开编辑后再保存。";
  }
  if (/invalid value in field '(name|address|username|port|tags)'/i.test(raw)) {
    return `保存失败：${raw}`;
  }
  if (/database_unavailable|数据库/.test(raw)) {
    return "本地数据库暂不可用，请先在恢复界面处理后再保存";
  }
  // 防御性：后端主机错误本应只含粗粒度原因；仍不把可能含秘密/键值对的长原文回显到 UI。
  const trimmed = raw.trim();
  if (
    trimmed.length > 0 &&
    trimmed.length <= 120 &&
    !/password|passphrase|secret|token|key\s*=|authorization/i.test(trimmed)
  ) {
    return `保存失败：${trimmed}`;
  }
  return "保存失败，请稍后重试";
}
