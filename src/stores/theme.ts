//! 主题偏好（PRD §9 / RT-09-04、RT-09-05、RT-09-06）。
//!
//! - 默认浅色（桌面工具浅色外壳 + 深色终端），可在“设置与帮助 → 外观”切换
//!   为跟随系统或深色；
//! - 偏好保存在本地 `localStorage`（全局持久化），存储不可用时静默降级为内存偏好；
//! - 通过 `data-theme` 与 `color-scheme` 应用到根元素，供 `styles.css` 切换内置主题；
//! - 只提供内置主题，不提供颜色编辑器；颜色不作为唯一状态表达（由 UI 层保证）。
//!
//! 纯逻辑 + 最小 DOM 依赖，便于单测：根元素、存储与 matchMedia 均可注入。

export type ThemePreference = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";

/** 本地存储键（带版本号，便于未来迁移）。 */
export const THEME_STORAGE_KEY = "auronex.theme.v1";

/** 系统深色媒体查询。 */
export const SYSTEM_DARK_QUERY = "(prefers-color-scheme: dark)";

/** 解析存储值：仅接受 `system` / `light` / `dark`，其它（含缺失、空串、非法值）回退 `light`。 */
export function parseThemePreference(raw: string | null | undefined): ThemePreference {
  if (raw === "light" || raw === "dark" || raw === "system") return raw;
  return "light";
}

/** 把偏好与当前系统值解析为实际主题。 */
export function resolveTheme(preference: ThemePreference, systemDark: boolean): ResolvedTheme {
  if (preference === "light") return "light";
  if (preference === "dark") return "dark";
  return systemDark ? "dark" : "light";
}

/** 把解析后的主题应用到根元素：`data-theme` 供 CSS 选择器使用，`color-scheme` 让原生控件/滚动条跟随。 */
export function applyResolvedTheme(root: HTMLElement, resolved: ResolvedTheme): void {
  if (root?.dataset) root.dataset.theme = resolved;
  if (root?.style) root.style.colorScheme = resolved;
}

export interface ThemeController {
  getPreference(): ThemePreference;
  setPreference(next: ThemePreference): void;
  /** 解除系统主题监听（页面卸载/测试清理用）；解除后不再响应系统主题变化。 */
  dispose(): void;
}

type ThemeStorage = Pick<Storage, "getItem" | "setItem">;

function defaultStorage(): ThemeStorage | null {
  try {
    const candidate = globalThis.localStorage;
    if (candidate && typeof candidate.getItem === "function" && typeof candidate.setItem === "function") {
      return candidate;
    }
  } catch {
    /* 存储不可用（隐私模式/权限限制）时静默降级 */
  }
  return null;
}

type LegacyMediaQueryList = MediaQueryList & {
  addListener?: (listener: (event: MediaQueryListEvent) => void) => void;
  removeListener?: (listener: (event: MediaQueryListEvent) => void) => void;
};

/**
 * 初始化主题控制并立即应用当前解析结果。
 *
 * @param root 根元素（通常为 `document.documentElement`）
 * @param storage 可注入存储；`undefined` 时尝试 `globalThis.localStorage`，`null` 表示不使用存储
 * @param matchMediaFn 可注入 `matchMedia`；缺省使用 `globalThis.matchMedia`
 */
export function initTheme(
  root: HTMLElement,
  storage?: ThemeStorage | null,
  matchMediaFn?: (query: string) => MediaQueryList,
): ThemeController {
  const store = storage === undefined ? defaultStorage() : storage;

  let preference: ThemePreference = "light";
  try {
    preference = parseThemePreference(store?.getItem(THEME_STORAGE_KEY));
  } catch {
    preference = "light";
  }

  // 取得系统深色媒体查询；环境不支持或抛错时按浅色处理且不监听。
  let mediaQueryList: MediaQueryList | null = null;
  try {
    if (typeof matchMediaFn === "function") {
      mediaQueryList = matchMediaFn(SYSTEM_DARK_QUERY);
    } else if (typeof globalThis.matchMedia === "function") {
      mediaQueryList = globalThis.matchMedia(SYSTEM_DARK_QUERY);
    }
  } catch {
    mediaQueryList = null;
  }

  let systemDark = Boolean(mediaQueryList?.matches);

  const apply = (): void => {
    applyResolvedTheme(root, resolveTheme(preference, systemDark));
  };

  const onSystemChange = (event: MediaQueryListEvent | { matches?: boolean }): void => {
    systemDark = typeof event?.matches === "boolean" ? event.matches : Boolean(mediaQueryList?.matches);
    // 只有“跟随系统”时才重绘；固定浅/深色不被系统变化覆盖，但系统值仍被记录。
    if (preference === "system") apply();
  };

  let detach: (() => void) | null = null;
  if (mediaQueryList) {
    try {
      if (typeof mediaQueryList.addEventListener === "function") {
        const handler = onSystemChange as (event: MediaQueryListEvent) => void;
        mediaQueryList.addEventListener("change", handler);
        detach = () => mediaQueryList?.removeEventListener("change", handler);
      } else {
        const legacy = mediaQueryList as LegacyMediaQueryList;
        if (typeof legacy.addListener === "function") {
          const handler = onSystemChange as (event: MediaQueryListEvent) => void;
          legacy.addListener(handler);
          detach = () => legacy.removeListener?.(handler);
        }
      }
    } catch {
      detach = null;
    }
  }

  apply();

  const persist = (next: ThemePreference): void => {
    try {
      store?.setItem(THEME_STORAGE_KEY, next);
    } catch {
      /* 写入失败时静默降级为内存偏好（RT-09-04 不因存储异常崩溃） */
    }
  };

  return {
    getPreference(): ThemePreference {
      return preference;
    },
    setPreference(next: ThemePreference): void {
      const normalized = parseThemePreference(next);
      preference = normalized;
      persist(normalized);
      apply();
    },
    dispose(): void {
      if (detach) {
        try {
          detach();
        } catch {
          /* 忽略解绑异常 */
        }
        detach = null;
      }
    },
  };
}
