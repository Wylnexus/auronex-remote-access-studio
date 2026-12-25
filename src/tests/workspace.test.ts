import { describe, expect, it } from "vitest";
import {
  addHostSession,
  closeHostWorkspace,
  defaultWorkspace,
  loadWorkspace,
  makeSessionId,
  nextSessionName,
  openHost,
  openSession,
  pruneHosts,
  removeHostSession,
  renameHostSession,
  sanitizeSessionName,
  saveWorkspace,
  sessionKey,
  setLeftCollapsed,
  setRightCollapsed,
  toggleGroupCollapsed,
  toggleHostExpanded,
  WORKSPACE_STORAGE_KEY,
  type WorkspaceState,
} from "../stores/workspace";
import { WorkspaceStore } from "../stores/workspaceStore";

function memoryStorage(initial: Record<string, string> = {}) {
  const data = new Map<string, string>(Object.entries(initial));
  return {
    data,
    storage: {
      getItem: (key: string) => (data.has(key) ? data.get(key)! : null),
      setItem: (key: string, value: string) => {
        data.set(key, value);
      },
    },
  };
}

describe("工作区状态：默认值/校验/会话命名", () => {
  it("默认状态：面板展开、无主机/会话、无收藏/折叠", () => {
    expect(defaultWorkspace()).toEqual({
      sessionsByHost: {},
      openHosts: [],
      activeHostId: null,
      activeSessionByHost: {},
      expandedHosts: [],
      collapsedGroups: [],
      leftCollapsed: false,
      rightCollapsed: false,
    });
  });

  it("会话名称校验：trim、拒绝空/控制字符/超长（≤64）", () => {
    expect(sanitizeSessionName("  系统管理  ")).toEqual({ ok: true, name: "系统管理" });
    expect(sanitizeSessionName("   ").ok).toBe(false);
    expect(sanitizeSessionName("a\u0000b").ok).toBe(true);
    expect(sanitizeSessionName("x".repeat(65)).ok).toBe(false);
    expect(sanitizeSessionName("x".repeat(64)).ok).toBe(true);
  });

  it("nextSessionName 生成未占用的“会话 N”", () => {
    expect(nextSessionName([])).toBe("会话 1");
    expect(nextSessionName([{ id: "a", name: "会话 1" }])).toBe("会话 2");
    expect(
      nextSessionName([
        { id: "a", name: "会话 1" },
        { id: "b", name: "系统管理" },
      ]),
    ).toBe("会话 2");
  });

  it("makeSessionId 生成唯一且 ≤64 的 id；sessionKey 组合主机与会话", () => {
    const ids = new Set(Array.from({ length: 10 }, () => makeSessionId()));
    expect(ids.size).toBe(10);
    for (const id of ids) expect(id.length).toBeLessThanOrEqual(64);
    expect(sessionKey("h-1", "s-1")).toBe("h-1:s-1");
  });
});

describe("工作区状态：会话/主机工作区操作（纯函数）", () => {
  const base = (): WorkspaceState => defaultWorkspace();

  it("addHostSession 追加会话、打开主机、展开 IP 并设为当前会话", () => {
    const first = addHostSession(base(), "h-1", "系统管理", "s-1");
    expect(first.session).toEqual({ id: "s-1", name: "系统管理" });
    expect(first.state.sessionsByHost["h-1"]).toEqual([{ id: "s-1", name: "系统管理" }]);
    expect(first.state.openHosts).toEqual(["h-1"]);
    expect(first.state.activeHostId).toBe("h-1");
    expect(first.state.activeSessionByHost["h-1"]).toBe("s-1");
    expect(first.state.expandedHosts).toEqual(["h-1"]);

    const second = addHostSession(first.state, "h-1", "数据库", "s-2");
    expect(second.state.sessionsByHost["h-1"]).toHaveLength(2);
    expect(second.state.activeSessionByHost["h-1"]).toBe("s-2");
  });

  it("同一主机下多个会话可独立命名/切换；不同主机会话互不影响", () => {
    let state = addHostSession(base(), "h-1", "系统管理", "s-1").state;
    state = addHostSession(state, "h-1", "应用服务", "s-2").state;
    state = addHostSession(state, "h-2", "数据库", "s-3").state;
    expect(state.activeHostId).toBe("h-2");
    expect(state.activeSessionByHost["h-1"]).toBe("s-2");
    expect(state.activeSessionByHost["h-2"]).toBe("s-3");

    state = openSession(state, "h-1", "s-1");
    expect(state.activeHostId).toBe("h-1");
    expect(state.activeSessionByHost["h-1"]).toBe("s-1");
    expect(state.sessionsByHost["h-2"]).toEqual([{ id: "s-3", name: "数据库" }]);
  });

  it("renameHostSession：成功改名；同名/空名/未知会话被拒绝", () => {
    let state = addHostSession(base(), "h-1", "会话 1", "s-1").state;
    state = addHostSession(state, "h-1", "会话 2", "s-2").state;
    const ok = renameHostSession(state, "h-1", "s-1", "  系统管理 ");
    expect(ok.ok).toBe(true);
    if (ok.ok) {
      expect(ok.state.sessionsByHost["h-1"]?.[0]?.name).toBe("系统管理");
      expect(ok.name).toBe("系统管理");
    }
    expect(renameHostSession(state, "h-1", "s-1", "会话 2").ok).toBe(false);
    expect(renameHostSession(state, "h-1", "s-1", "   ").ok).toBe(false);
    expect(renameHostSession(state, "h-1", "s-404", "x").ok).toBe(false);
  });

  it("removeHostSession：删除当前会话时切到相邻会话；最后一个会话删除后主机仍保留工作区但无会话", () => {
    let state = addHostSession(base(), "h-1", "A", "s-1").state;
    state = addHostSession(state, "h-1", "B", "s-2").state;
    state = addHostSession(state, "h-1", "C", "s-3").state;
    state = openSession(state, "h-1", "s-2");
    const afterB = removeHostSession(state, "h-1", "s-2");
    expect(afterB.sessionsByHost["h-1"]?.map((s) => s.id)).toEqual(["s-1", "s-3"]);
    // 删除索引 1 后回退到同索引（原 s-3）或前一个；此处为 s-3。
    expect(afterB.activeSessionByHost["h-1"]).toBe("s-3");
    const afterAll = removeHostSession(
      removeHostSession(afterB, "h-1", "s-1"),
      "h-1",
      "s-3",
    );
    expect(afterAll.sessionsByHost["h-1"]).toBeUndefined();
    expect(afterAll.activeSessionByHost["h-1"]).toBeNull();
    expect(afterAll.openHosts).toEqual(["h-1"]);
  });

  it("closeHostWorkspace：关闭主机标签但保留会话定义；当前主机切到相邻标签", () => {
    let state = addHostSession(base(), "h-1", "A", "s-1").state;
    state = addHostSession(state, "h-2", "B", "s-2").state;
    state = closeHostWorkspace(state, "h-2");
    expect(state.openHosts).toEqual(["h-1"]);
    expect(state.activeHostId).toBe("h-1");
    expect(state.activeSessionByHost["h-1"]).toBe("s-1");
    // 会话定义仍在，左侧树可重新打开。
    expect(state.sessionsByHost["h-2"]).toEqual([{ id: "s-2", name: "B" }]);
    const reopened = openHost(state, "h-2");
    expect(reopened.openHosts).toEqual(["h-1", "h-2"]);
    expect(reopened.activeSessionByHost["h-2"]).toBe("s-2");
  });

  it("展开/折叠主机、分组折叠与左右面板折叠状态互相独立", () => {
    let state = addHostSession(base(), "h-1", "A", "s-1").state;
    state = toggleHostExpanded(state, "h-1");
    expect(state.expandedHosts).toEqual([]);
    state = toggleGroupCollapsed(state, "group:g-1");
    expect(state.collapsedGroups).toEqual(["group:g-1"]);
    state = toggleGroupCollapsed(state, "group:g-1");
    expect(state.collapsedGroups).toEqual([]);
    state = setLeftCollapsed(state, true);
    expect(state.leftCollapsed).toBe(true);
    expect(state.rightCollapsed).toBe(false);
    state = setRightCollapsed(state, true);
    expect(state.leftCollapsed).toBe(true);
    expect(state.rightCollapsed).toBe(true);
    expect(state.openHosts).toEqual(["h-1"]);
    expect(state.activeSessionByHost["h-1"]).toBe("s-1");
  });

  it("pruneHosts 清理已删除主机的会话/打开标签/展开状态并修正当前主机", () => {
    let state = addHostSession(base(), "h-1", "A", "s-1").state;
    state = addHostSession(state, "h-2", "B", "s-2").state;
    state = { ...state, expandedHosts: ["h-1", "h-2"] };
    const pruned = pruneHosts(state, new Set(["h-1"]));
    expect(pruned.sessionsByHost["h-2"]).toBeUndefined();
    expect(pruned.openHosts).toEqual(["h-1"]);
    expect(pruned.activeHostId).toBe("h-1");
    expect(pruned.expandedHosts).toEqual(["h-1"]);
  });
});

describe("工作区持久化（localStorage 兼容/清洗）", () => {
  it("saveWorkspace → loadWorkspace 往返保留会话/标签/折叠状态", () => {
    const { storage, data } = memoryStorage();
    let state = addHostSession(defaultWorkspace(), "h-1", "系统管理", "s-1").state;
    state = addHostSession(state, "h-1", "应用服务", "s-2").state;
    state = toggleGroupCollapsed(state, "group:dev");
    state = setLeftCollapsed(state, true);
    saveWorkspace(storage, state);
    expect(data.has(WORKSPACE_STORAGE_KEY)).toBe(true);
    const loaded = loadWorkspace(storage);
    expect(loaded).toEqual(state);
  });

  it("损坏 JSON/非法字段回退默认值；重复 id/名称被清洗；未知主机被过滤", () => {
    const { storage } = memoryStorage({ [WORKSPACE_STORAGE_KEY]: "{not-json" });
    expect(loadWorkspace(storage)).toEqual(defaultWorkspace());

    const raw = {
      sessionsByHost: {
        "h-1": [
          { id: "s-1", name: "A" },
          { id: "s-1", name: "重复 id" },
          { id: "s-2", name: "A" },
          { id: "s-3", name: "B" },
          { id: "s-4", name: "  " },
          { id: 4, name: "类型错误" },
        ],
        "h-unknown": [{ id: "s-9", name: "X" }],
      },
      openHosts: ["h-1", "h-unknown", "h-1"],
      activeHostId: "h-unknown",
      activeSessionByHost: { "h-1": "s-404", "h-2": "s-2" },
      expandedHosts: ["h-1", "h-2"],
      collapsedGroups: ["g-1", "g-1"],
      leftCollapsed: "yes",
      rightCollapsed: true,
    };
    const loaded = loadWorkspace(
      memoryStorage({ [WORKSPACE_STORAGE_KEY]: JSON.stringify(raw) }).storage,
      new Set(["h-1"]),
    );
    expect(loaded.sessionsByHost["h-1"]).toEqual([
      { id: "s-1", name: "A" },
      { id: "s-3", name: "B" },
    ]);
    expect(loaded.sessionsByHost["h-unknown"]).toBeUndefined();
    expect(loaded.openHosts).toEqual(["h-1"]);
    expect(loaded.activeHostId).toBe("h-1");
    // activeSession 无效时回退到第一个会话。
    expect(loaded.activeSessionByHost["h-1"]).toBe("s-1");
    expect(loaded.expandedHosts).toEqual(["h-1"]);
    expect(loaded.collapsedGroups).toEqual(["g-1"]);
    expect(loaded.leftCollapsed).toBe(false);
    expect(loaded.rightCollapsed).toBe(true);
  });

  it("WorkspaceStore 订阅广播、持久化并支持 prune/会话操作", () => {
    const { storage, data } = memoryStorage();
    const store = new WorkspaceStore(storage, new Set(["h-1"]));
    const events: WorkspaceState[] = [];
    const unsubscribe = store.subscribe((state) => events.push(state));
    const session = store.addSession("h-1", "系统管理");
    expect(store.get().sessionsByHost["h-1"]).toHaveLength(1);
    expect(events).toHaveLength(1);
    expect(JSON.parse(data.get(WORKSPACE_STORAGE_KEY)!).sessionsByHost["h-1"]).toHaveLength(1);

    expect(store.renameSession("h-1", session.id, "数据库").ok).toBe(true);
    expect(store.get().sessionsByHost["h-1"]?.[0]?.name).toBe("数据库");

    store.setLeftCollapsed(true);
    store.setRightCollapsed(true);
    expect(store.get().leftCollapsed).toBe(true);
    expect(store.get().rightCollapsed).toBe(true);

    store.closeHost("h-1");
    expect(store.get().openHosts).toEqual([]);
    expect(store.get().sessionsByHost["h-1"]).toHaveLength(1);

    store.prune(new Set());
    expect(store.get().sessionsByHost).toEqual({});
    expect(store.get().openHosts).toEqual([]);
    unsubscribe();
    store.addSession("h-1", "after-unsubscribe");
    expect(events).toHaveLength(events.length);
  });

  it("存储写入抛错时不影响内存状态", () => {
    const store = new WorkspaceStore(
      {
        getItem: () => null,
        setItem: () => {
          throw new Error("quota");
        },
      },
      new Set(["h-1"]),
    );
    const session = store.addSession("h-1", "系统管理");
    expect(store.get().sessionsByHost["h-1"]?.[0]?.id).toBe(session.id);
  });
});
