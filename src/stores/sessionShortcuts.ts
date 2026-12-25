//! 子标签复制快捷键的纯逻辑（不触碰 DOM）：
//! - macOS：`⌘D`（Meta+D，不拦截 Ctrl+D，终端内 Ctrl+D 仍是 EOF）；
//! - Windows/Linux：`Ctrl+Shift+D`（不拦截 Ctrl+D / Ctrl+C 等终端控制键）；
//! - 其它修饰键组合不触发。可在测试中显式传入 platform 字符串。

export interface DuplicateKeyLike {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey?: boolean;
}

export function isMacPlatform(platform?: string): boolean {
  const value = platform ?? (typeof navigator !== "undefined" ? navigator.platform : "");
  return /Mac|iPhone|iPad|iPod/i.test(value);
}

/** 复制当前子标签为下一个“标签N”的快捷键判定。 */
export function isDuplicateSessionShortcut(
  event: DuplicateKeyLike,
  platform?: string,
): boolean {
  if (event.key.toLowerCase() !== "d") return false;
  if (event.altKey) return false;
  if (isMacPlatform(platform)) {
    return event.metaKey && !event.ctrlKey && !event.shiftKey;
  }
  return event.ctrlKey && event.shiftKey && !event.metaKey;
}

export function duplicateSessionShortcutLabel(platform?: string): string {
  return isMacPlatform(platform) ? "⌘D" : "Ctrl+Shift+D";
}
