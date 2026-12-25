//! 原生文件拖拽事件封装（Tauri v2 `onDragDropEvent`）。
//! 仅此模块访问 `@tauri-apps/api/webview`；页面/组件通过 `listenFileDrops` 订阅，
//! 保持 IPC 集中（PROJECT_STRUCTURE §4）。拖拽事件由 Tauri 原生窗口处理
//! （`dragDropEnabled` 默认开启），返回本机文件路径，供 SFTP 上传使用。

import { getCurrentWebview } from "@tauri-apps/api/webview";

export interface FileDropEvent {
  type: "enter" | "over" | "drop" | "leave";
  /** 拖入/释放的文件绝对路径（`over`/`leave` 为空数组）。 */
  paths: string[];
  /** 物理像素坐标（`leave` 为 null）；乘以 devicePixelRatio 的倒数得到 CSS 坐标。 */
  x: number | null;
  y: number | null;
}

type Payload =
  | { type: "enter"; paths: string[]; position: { x: number; y: number } }
  | { type: "over"; position: { x: number; y: number } }
  | { type: "drop"; paths: string[]; position: { x: number; y: number } }
  | { type: "leave" };

export async function listenFileDrops(
  handler: (event: FileDropEvent) => void,
): Promise<() => void> {
  return getCurrentWebview().onDragDropEvent((event) => {
    const payload = event.payload as unknown as Payload;
    if (payload.type === "leave") {
      handler({ type: "leave", paths: [], x: null, y: null });
      return;
    }
    handler({
      type: payload.type,
      paths: payload.type === "over" ? [] : payload.paths,
      x: payload.position.x,
      y: payload.position.y,
    });
  });
}
