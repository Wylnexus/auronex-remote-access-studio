import { describe, expect, it } from "vitest";
import {
  duplicateSessionShortcutLabel,
  isDuplicateSessionShortcut,
  isMacPlatform,
  type DuplicateKeyLike,
} from "../stores/sessionShortcuts";

function key(overrides: Partial<DuplicateKeyLike> = {}): DuplicateKeyLike {
  return {
    key: "d",
    metaKey: false,
    ctrlKey: false,
    shiftKey: false,
    altKey: false,
    ...overrides,
  };
}

describe("复制子标签快捷键（纯逻辑）", () => {
  it("macOS 使用 ⌘D（Meta+D），不拦截 Ctrl+D / 带 Shift 组合", () => {
    expect(isDuplicateSessionShortcut(key({ metaKey: true }), "MacIntel")).toBe(true);
    expect(isDuplicateSessionShortcut(key({ key: "D", metaKey: true }), "MacIntel")).toBe(true);
    expect(isDuplicateSessionShortcut(key({ ctrlKey: true }), "MacIntel")).toBe(false);
    expect(isDuplicateSessionShortcut(key({ metaKey: true, shiftKey: true }), "MacIntel")).toBe(false);
    expect(isDuplicateSessionShortcut(key({ metaKey: true, ctrlKey: true }), "MacIntel")).toBe(false);
    expect(isDuplicateSessionShortcut(key({ metaKey: true, altKey: true }), "MacIntel")).toBe(false);
    // 终端内 Ctrl+D 必须保留为 EOF，不能被复制快捷键吞掉。
    expect(isDuplicateSessionShortcut(key({ ctrlKey: true }), "MacIntel")).toBe(false);
  });

  it("Windows/Linux 使用 Ctrl+Shift+D，不拦截 Ctrl+D / ⌘D", () => {
    expect(isDuplicateSessionShortcut(key({ ctrlKey: true, shiftKey: true }), "Win32")).toBe(true);
    expect(isDuplicateSessionShortcut(key({ ctrlKey: true, shiftKey: true }), "Linux x86_64")).toBe(true);
    expect(isDuplicateSessionShortcut(key({ ctrlKey: true }), "Win32")).toBe(false);
    expect(isDuplicateSessionShortcut(key({ ctrlKey: true }), "Linux x86_64")).toBe(false);
    expect(isDuplicateSessionShortcut(key({ metaKey: true }), "Win32")).toBe(false);
    expect(isDuplicateSessionShortcut(key({ metaKey: true }), "Linux x86_64")).toBe(false);
    expect(isDuplicateSessionShortcut(key({ ctrlKey: true, shiftKey: true, metaKey: true }), "Win32")).toBe(false);
  });

  it("其它按键或非 D 键不触发", () => {
    for (const k of ["a", "c", "v", "f", "w", "Enter", "Escape", ""]) {
      expect(isDuplicateSessionShortcut(key({ key: k, metaKey: true }), "MacIntel")).toBe(false);
      expect(
        isDuplicateSessionShortcut(key({ key: k, ctrlKey: true, shiftKey: true }), "Win32"),
      ).toBe(false);
    }
  });

  it("平台识别与快捷键文案", () => {
    expect(isMacPlatform("MacIntel")).toBe(true);
    expect(isMacPlatform("iPhone")).toBe(true);
    expect(isMacPlatform("Win32")).toBe(false);
    expect(isMacPlatform("Linux x86_64")).toBe(false);
    expect(duplicateSessionShortcutLabel("MacIntel")).toBe("⌘D");
    expect(duplicateSessionShortcutLabel("Win32")).toBe("Ctrl+Shift+D");
    expect(duplicateSessionShortcutLabel("Linux x86_64")).toBe("Ctrl+Shift+D");
  });
});
