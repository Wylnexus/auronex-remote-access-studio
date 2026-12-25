import { describe, expect, it } from "vitest";
import {
  SYSTEM_DARK_QUERY,
  THEME_STORAGE_KEY,
  applyResolvedTheme,
  initTheme,
  parseThemePreference,
  resolveTheme,
} from "../stores/theme";

// 所有 DOM/存储/matchMedia 依赖均用最小假对象注入，不依赖 jsdom。

interface FakeRoot {
  dataset: Record<string, string>;
  style: Record<string, string>;
}

function makeRoot(): { root: HTMLElement; fake: FakeRoot } {
  const fake: FakeRoot = { dataset: {}, style: {} };
  return { root: fake as unknown as HTMLElement, fake };
}

interface FakeStorage {
  storage: Pick<Storage, "getItem" | "setItem">;
  data: Map<string, string>;
}

function makeStorage(
  initial: Record<string, string> = {},
  options: { throwOnRead?: boolean; throwOnWrite?: boolean } = {},
): FakeStorage {
  const data = new Map<string, string>(Object.entries(initial));
  const storage = {
    getItem(key: string): string | null {
      if (options.throwOnRead) throw new Error("storage read denied");
      return data.has(key) ? data.get(key)! : null;
    },
    setItem(key: string, value: string): void {
      if (options.throwOnWrite) throw new Error("storage write denied");
      data.set(key, value);
    },
  };
  return { storage: storage as Pick<Storage, "getItem" | "setItem">, data };
}

interface FakeMedia {
  mql: MediaQueryList;
  queries: string[];
  setSystemDark(value: boolean): void;
  listenerCount(): number;
}

function makeMedia(initialDark: boolean): FakeMedia {
  let matches = initialDark;
  const listeners = new Set<(event: MediaQueryListEvent) => void>();
  const queries: string[] = [];
  const mql = {
    get matches(): boolean {
      return matches;
    },
    media: SYSTEM_DARK_QUERY,
    addEventListener(type: string, listener: (event: MediaQueryListEvent) => void): void {
      if (type === "change") listeners.add(listener);
    },
    removeEventListener(type: string, listener: (event: MediaQueryListEvent) => void): void {
      if (type === "change") listeners.delete(listener);
    },
  };
  return {
    mql: mql as unknown as MediaQueryList,
    queries,
    setSystemDark(value: boolean): void {
      matches = value;
      const event = { matches: value, media: SYSTEM_DARK_QUERY } as MediaQueryListEvent;
      for (const listener of [...listeners]) listener(event);
    },
    listenerCount: () => listeners.size,
  };
}

function mediaFn(fake: FakeMedia): (query: string) => MediaQueryList {
  return (query: string) => {
    fake.queries.push(query);
    return fake.mql;
  };
}

describe("主题偏好纯函数（RT-09-04）", () => {
  it("parseThemePreference 只接受 system/light/dark，其余回退 light（默认浅色外壳）", () => {
    expect(parseThemePreference("system")).toBe("system");
    expect(parseThemePreference("light")).toBe("light");
    expect(parseThemePreference("dark")).toBe("dark");
    for (const raw of [null, undefined, "", "Dark", "LIGHT", "auto", " dark", "dark ", "blue", "0"]) {
      expect(parseThemePreference(raw)).toBe("light");
    }
  });

  it("resolveTheme：system 跟随系统值，固定值覆盖系统值", () => {
    expect(resolveTheme("system", false)).toBe("light");
    expect(resolveTheme("system", true)).toBe("dark");
    expect(resolveTheme("light", true)).toBe("light");
    expect(resolveTheme("light", false)).toBe("light");
    expect(resolveTheme("dark", false)).toBe("dark");
    expect(resolveTheme("dark", true)).toBe("dark");
  });

  it("applyResolvedTheme 同时设置 data-theme 与 color-scheme", () => {
    const { root, fake } = makeRoot();
    applyResolvedTheme(root, "dark");
    expect(fake.dataset.theme).toBe("dark");
    expect(fake.style.colorScheme).toBe("dark");
    applyResolvedTheme(root, "light");
    expect(fake.dataset.theme).toBe("light");
    expect(fake.style.colorScheme).toBe("light");
  });
});

describe("initTheme 默认浅色、可切换跟随系统/深色（RT-09-04、RT-09-06）", () => {
  it("无存储时默认 light：即便系统为深色也保持浅色外壳，切换 system 后跟随系统", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(true);
    const { storage } = makeStorage();
    const controller = initTheme(root, storage, mediaFn(media));
    expect(controller.getPreference()).toBe("light");
    expect(fake.dataset.theme).toBe("light");
    expect(fake.style.colorScheme).toBe("light");
    expect(media.queries).toEqual([SYSTEM_DARK_QUERY]);
    expect(media.listenerCount()).toBe(1);
    controller.setPreference("system");
    expect(fake.dataset.theme).toBe("dark");
    expect(fake.style.colorScheme).toBe("dark");
    controller.dispose();
  });

  it("系统为浅色时默认 light", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const controller = initTheme(root, makeStorage().storage, mediaFn(media));
    expect(controller.getPreference()).toBe("light");
    expect(fake.dataset.theme).toBe("light");
    expect(fake.style.colorScheme).toBe("light");
    controller.dispose();
  });

  it("跟随系统时，系统浅/深变化实时更新根元素", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const controller = initTheme(
      root,
      makeStorage({ [THEME_STORAGE_KEY]: "system" }).storage,
      mediaFn(media),
    );
    expect(fake.dataset.theme).toBe("light");

    media.setSystemDark(true);
    expect(fake.dataset.theme).toBe("dark");
    expect(fake.style.colorScheme).toBe("dark");
    expect(controller.getPreference()).toBe("system");

    media.setSystemDark(false);
    expect(fake.dataset.theme).toBe("light");
    expect(fake.style.colorScheme).toBe("light");
    controller.dispose();
  });

  it("存储中的非法值回退 light（不随系统变深）", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(true);
    const { storage } = makeStorage({ [THEME_STORAGE_KEY]: "not-a-theme" });
    const controller = initTheme(root, storage, mediaFn(media));
    expect(controller.getPreference()).toBe("light");
    expect(fake.dataset.theme).toBe("light");
    controller.setPreference("system");
    expect(fake.dataset.theme).toBe("dark");
    media.setSystemDark(false);
    expect(fake.dataset.theme).toBe("light");
    controller.dispose();
  });

  it("matchMedia 不可用（抛错或返回空）时按浅色处理且不崩溃、不监听", () => {
    const first = makeRoot();
    const throwing = initTheme(first.root, makeStorage().storage, () => {
      throw new Error("matchMedia unavailable");
    });
    expect(first.fake.dataset.theme).toBe("light");
    expect(throwing.getPreference()).toBe("light");
    throwing.setPreference("dark");
    expect(first.fake.dataset.theme).toBe("dark");
    throwing.dispose();

    const second = makeRoot();
    const missing = initTheme(second.root, makeStorage().storage, (() =>
      undefined) as unknown as (query: string) => MediaQueryList);
    expect(second.fake.dataset.theme).toBe("light");
    missing.setPreference("dark");
    expect(second.fake.dataset.theme).toBe("dark");
    missing.dispose();
  });

  it("未注入 storage 且环境无 localStorage 时不崩溃（Node/受限 WebView 降级）", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const controller = initTheme(root, undefined, mediaFn(media));
    expect(controller.getPreference()).toBe("light");
    expect(fake.dataset.theme).toBe("light");
    controller.setPreference("dark");
    expect(fake.dataset.theme).toBe("dark");
    controller.dispose();
  });
});

describe("initTheme 手动切换与持久化（RT-09-04）", () => {
  it("存储中的 light/dark 覆盖系统值，且系统变化不覆盖固定偏好", () => {
    const darkRoot = makeRoot();
    const darkMedia = makeMedia(false);
    const darkStore = makeStorage({ [THEME_STORAGE_KEY]: "dark" });
    const dark = initTheme(darkRoot.root, darkStore.storage, mediaFn(darkMedia));
    expect(dark.getPreference()).toBe("dark");
    expect(darkRoot.fake.dataset.theme).toBe("dark");
    expect(darkRoot.fake.style.colorScheme).toBe("dark");
    darkMedia.setSystemDark(true);
    expect(darkRoot.fake.dataset.theme).toBe("dark");
    darkMedia.setSystemDark(false);
    expect(darkRoot.fake.dataset.theme).toBe("dark");
    dark.dispose();

    const lightRoot = makeRoot();
    const lightMedia = makeMedia(true);
    const lightStore = makeStorage({ [THEME_STORAGE_KEY]: "light" });
    const light = initTheme(lightRoot.root, lightStore.storage, mediaFn(lightMedia));
    expect(light.getPreference()).toBe("light");
    expect(lightRoot.fake.dataset.theme).toBe("light");
    lightMedia.setSystemDark(false);
    expect(lightRoot.fake.dataset.theme).toBe("light");
    light.dispose();
  });

  it("setPreference 写入存储并立即应用", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const { storage, data } = makeStorage();
    const controller = initTheme(root, storage, mediaFn(media));

    controller.setPreference("dark");
    expect(controller.getPreference()).toBe("dark");
    expect(data.get(THEME_STORAGE_KEY)).toBe("dark");
    expect(fake.dataset.theme).toBe("dark");
    expect(fake.style.colorScheme).toBe("dark");

    controller.setPreference("light");
    expect(controller.getPreference()).toBe("light");
    expect(data.get(THEME_STORAGE_KEY)).toBe("light");
    expect(fake.dataset.theme).toBe("light");

    controller.setPreference("system");
    expect(controller.getPreference()).toBe("system");
    expect(data.get(THEME_STORAGE_KEY)).toBe("system");
    // 跟随系统：使用当前系统值（浅色）。
    expect(fake.dataset.theme).toBe("light");
    controller.dispose();
  });

  it("从固定深色切回 system 时立即使用当前系统值，并恢复跟随变化", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const { storage, data } = makeStorage({ [THEME_STORAGE_KEY]: "dark" });
    const controller = initTheme(root, storage, mediaFn(media));
    expect(fake.dataset.theme).toBe("dark");

    controller.setPreference("system");
    expect(data.get(THEME_STORAGE_KEY)).toBe("system");
    expect(fake.dataset.theme).toBe("light");

    media.setSystemDark(true);
    expect(fake.dataset.theme).toBe("dark");
    controller.dispose();
  });

  it("固定偏好期间记录系统值，之后切回 system 使用最新系统值", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const { storage } = makeStorage({ [THEME_STORAGE_KEY]: "light" });
    const controller = initTheme(root, storage, mediaFn(media));
    expect(fake.dataset.theme).toBe("light");

    media.setSystemDark(true); // 固定偏好下不重绘，但系统值已更新
    expect(fake.dataset.theme).toBe("light");

    controller.setPreference("system");
    expect(fake.dataset.theme).toBe("dark");
    controller.dispose();
  });

  it("偏好写入失败时静默降级为内存偏好，不抛出且界面仍切换", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const { storage } = makeStorage({}, { throwOnWrite: true });
    const controller = initTheme(root, storage, mediaFn(media));
    expect(() => controller.setPreference("dark")).not.toThrow();
    expect(controller.getPreference()).toBe("dark");
    expect(fake.dataset.theme).toBe("dark");
    controller.dispose();
  });

  it("偏好读取抛错时回退 light，不崩溃；仍可切换跟随系统", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(true);
    const { storage } = makeStorage({}, { throwOnRead: true });
    const controller = initTheme(root, storage, mediaFn(media));
    expect(controller.getPreference()).toBe("light");
    expect(fake.dataset.theme).toBe("light");
    controller.setPreference("system");
    expect(fake.dataset.theme).toBe("dark");
    media.setSystemDark(false);
    expect(fake.dataset.theme).toBe("light");
    controller.dispose();
  });

  it("storage 显式传 null 时不读写存储，仅内存偏好", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const controller = initTheme(root, null, mediaFn(media));
    controller.setPreference("dark");
    expect(controller.getPreference()).toBe("dark");
    expect(fake.dataset.theme).toBe("dark");
    controller.dispose();
  });
});

describe("initTheme 监听与清理（RT-09-06 无障碍/资源释放）", () => {
  it("dispose 后移除系统主题监听，不再响应系统变化，但手动切换仍可用", () => {
    const { root, fake } = makeRoot();
    const media = makeMedia(false);
    const controller = initTheme(
      root,
      makeStorage({ [THEME_STORAGE_KEY]: "system" }).storage,
      mediaFn(media),
    );
    expect(media.listenerCount()).toBe(1);

    controller.dispose();
    expect(media.listenerCount()).toBe(0);

    media.setSystemDark(true);
    expect(fake.dataset.theme).toBe("light"); // 已解绑，不更新
    expect(controller.getPreference()).toBe("system");

    controller.setPreference("dark");
    expect(fake.dataset.theme).toBe("dark");
    controller.dispose(); // 幂等：重复 dispose 不抛错
  });

  it("兼容旧式 addListener/removeListener 的 MediaQueryList", () => {
    const { root, fake } = makeRoot();
    let matches = false;
    const listeners = new Set<(event: MediaQueryListEvent) => void>();
    const legacyMql = {
      get matches() {
        return matches;
      },
      media: SYSTEM_DARK_QUERY,
      addListener(listener: (event: MediaQueryListEvent) => void) {
        listeners.add(listener);
      },
      removeListener(listener: (event: MediaQueryListEvent) => void) {
        listeners.delete(listener);
      },
    } as unknown as MediaQueryList;
    const controller = initTheme(
      root,
      makeStorage({ [THEME_STORAGE_KEY]: "system" }).storage,
      () => legacyMql,
    );
    expect(fake.dataset.theme).toBe("light");
    expect(listeners.size).toBe(1);

    matches = true;
    for (const listener of [...listeners]) {
      listener({ matches: true, media: SYSTEM_DARK_QUERY } as MediaQueryListEvent);
    }
    expect(fake.dataset.theme).toBe("dark");

    controller.dispose();
    expect(listeners.size).toBe(0);
  });

  it("监听注册抛错时仍可应用主题与手动切换", () => {
    const { root, fake } = makeRoot();
    const broken = {
      matches: false,
      media: SYSTEM_DARK_QUERY,
      addEventListener() {
        throw new Error("listener registration failed");
      },
      removeEventListener() {},
    } as unknown as MediaQueryList;
    const controller = initTheme(root, makeStorage().storage, () => broken);
    expect(fake.dataset.theme).toBe("light");
    controller.setPreference("dark");
    expect(fake.dataset.theme).toBe("dark");
    expect(() => controller.dispose()).not.toThrow();
  });
});
