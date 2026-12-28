//! SFTP 远程路径纯逻辑（POSIX 路径规范化/拼接），供 SFTP 侧栏与面板共用。

/** 取路径最后一段作为名称。 */
export function baseName(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  const index = trimmed.lastIndexOf("/");
  return index >= 0 ? trimmed.slice(index + 1) : trimmed;
}

/** 远端路径拼接（当前目录 + 名称）；绝对路径原样返回。 */
export function joinRemote(base: string, name: string): string {
  if (name.startsWith("/")) return name;
  return `${base.replace(/\/+$/, "")}/${name}`;
}

/** 规范化远端绝对路径：折叠重复斜杠、解析 `.`/`..`，永不越出根目录。 */
export function normalizeRemotePath(path: string): string {
  const raw = (path || "/").trim();
  if (!raw || raw === ".") return "/";
  const absolute = raw.startsWith("/") ? raw : `/${raw}`;
  const parts: string[] = [];
  for (const part of absolute.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") parts.pop();
    else parts.push(part);
  }
  return `/${parts.join("/")}`;
}

/** 返回从根到该路径的全部祖先路径（含根与自身）。 */
export function ancestorsOf(path: string): string[] {
  const normalized = normalizeRemotePath(path);
  const parts = normalized.split("/").filter(Boolean);
  const result = ["/"];
  let current = "";
  for (const part of parts) {
    current += `/${part}`;
    result.push(current);
  }
  return result;
}

/** 路径深度（根为 0）。 */
export function depthOf(path: string): number {
  return normalizeRemotePath(path).split("/").filter(Boolean).length;
}
