//! SFTP 拖拽上传的纯逻辑（无 DOM/IPC，可单测）：
//! - 从拖入路径提取文件名（兼容 `/` 与 `\` 分隔符）；
//! - 跳过文件夹（路径以分隔符结尾）、空路径、`.`/`..`；
//! - 跳过当前目录已存在的同名项（上传不覆盖已有目标）与同批重复同名项；
//! - 其余进入 `accepted`，由调用方入队 `sftp_upload`。

export interface DroppedUpload {
  path: string;
  name: string;
  /** 由调用方补充的远端完整路径在入队时计算；此处仅保存名称。 */
}

export interface DroppedSkip {
  path: string;
  name: string;
  reason: string;
}

export interface DropPlan {
  accepted: DroppedUpload[];
  skipped: DroppedSkip[];
}

/** 取路径最后一段作为文件名；无有效名称时返回空串。 */
export function baseNameOfPath(path: string): string {
  const trimmed = path.trim();
  if (!trimmed) return "";
  const withoutTrailing = trimmed.replace(/[\\/]+$/, "");
  if (!withoutTrailing) return "";
  const index = Math.max(withoutTrailing.lastIndexOf("/"), withoutTrailing.lastIndexOf("\\"));
  const name = index >= 0 ? withoutTrailing.slice(index + 1) : withoutTrailing;
  // Windows 盘符根（C:\）没有文件名。
  return /^[A-Za-z]:$/.test(name) ? "" : name;
}

/** 路径是否指向文件夹（以分隔符结尾）或显然不是文件。 */
export function looksLikeDirectoryPath(path: string): boolean {
  const trimmed = path.trim();
  if (!trimmed) return true;
  return /[\\/]$/.test(trimmed);
}

/**
 * 计算拖拽文件的上传计划：
 * - `existingNames` 为当前远端目录已有条目名（不覆盖，跳过并给出原因）；
 * - 同批中重复的 basename 仅接受第一个（其余标记重复跳过）。
 */
export function planDroppedUploads(
  paths: readonly string[],
  existingNames: Iterable<string>,
): DropPlan {
  const accepted: DroppedUpload[] = [];
  const skipped: DroppedSkip[] = [];
  const taken = new Set<string>(existingNames);
  const queuedInBatch = new Set<string>();

  for (const raw of paths) {
    const path = raw.trim();
    if (!path) {
      skipped.push({ path: raw, name: "", reason: "路径为空" });
      continue;
    }
    if (looksLikeDirectoryPath(path)) {
      const name = baseNameOfPath(path);
      skipped.push({
        path,
        name,
        reason: "文件夹拖拽上传暂不支持（请压缩或逐个上传文件）",
      });
      continue;
    }
    const name = baseNameOfPath(path);
    if (!name || name === "." || name === "..") {
      skipped.push({ path, name, reason: "无法识别文件名" });
      continue;
    }
    if (taken.has(name)) {
      skipped.push({
        path,
        name,
        reason: queuedInBatch.has(name)
          ? "本次拖拽中有同名文件，仅上传第一个"
          : "当前目录已存在同名项（不覆盖已有文件）",
      });
      continue;
    }
    taken.add(name);
    queuedInBatch.add(name);
    accepted.push({ path, name });
  }
  return { accepted, skipped };
}

/** 判断 CSS 坐标 (x, y) 是否落在矩形内（用于判断拖拽是否位于右侧 SFTP 面板）。 */
export function pointInRect(
  x: number,
  y: number,
  rect: { left: number; top: number; right: number; bottom: number },
): boolean {
  return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
}

/** 物理像素坐标 → CSS 像素（按 devicePixelRatio 缩放；非法 dpr 回退 1）。 */
export function toCssPoint(
  physicalX: number,
  physicalY: number,
  devicePixelRatio: number,
): { x: number; y: number } {
  const dpr = Number.isFinite(devicePixelRatio) && devicePixelRatio > 0 ? devicePixelRatio : 1;
  return { x: physicalX / dpr, y: physicalY / dpr };
}
