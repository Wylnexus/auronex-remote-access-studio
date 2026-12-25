import { describe, expect, it } from "vitest";
import {
  buildSidebarTree,
  compareHosts,
  DEFAULT_SIDEBAR_FILTERS,
  displayHostAddress,
  hostMatchesText,
  hostSubtitle,
  type SidebarFilters,
} from "../stores/sidebarTree";
import type { GroupView, HostView } from "../services/tauri_api/hosts";

function host(overrides: Partial<HostView> & { id: string }): HostView {
  return {
    name: overrides.id,
    groupId: null,
    address: "10.0.0.1",
    port: 22,
    username: "root",
    tagsJson: "[]",
    hasSavedPassword: false,
    favorite: false,
    lastConnectedAt: null,
    updatedAt: 100,
    ...overrides,
  };
}

function group(id: string, name: string, updatedAt = 100): GroupView {
  return { id, name, updatedAt };
}

const FILTERS: SidebarFilters = { ...DEFAULT_SIDEBAR_FILTERS };

describe("左侧主机树：收藏/分组/未分组（RT-05-01/02）", () => {
  const hosts = [
    host({ id: "h-prod", address: "192.168.1.20", groupId: "g-prod", favorite: true }),
    host({ id: "h-dev", address: "10.10.10.10", groupId: "g-dev" }),
    host({ id: "h-dev2", address: "10.10.10.11", groupId: "g-dev" }),
    host({ id: "h-free", address: "172.16.0.5" }),
    host({ id: "h-ghost", address: "172.16.0.9", groupId: "g-missing" }),
  ];
  const groups = [group("g-prod", "生产环境"), group("g-dev", "开发环境"), group("g-empty", "空分组")];

  it("收藏置顶且不重复出现在原分组；分组按名称排序；未知分组/无分组归入“未分组”", () => {
    const sections = buildSidebarTree(hosts, groups, FILTERS);
    expect(sections.map((section) => [section.kind, section.title])).toEqual([
      ["favorites", "收藏"],
      ["group", "开发环境"],
      ["group", "空分组"],
      ["group", "生产环境"],
      ["ungrouped", "未分组"],
    ]);
    expect(sections[0]!.hosts.map((h) => h.id)).toEqual(["h-prod"]);
    expect(sections[1]!.hosts.map((h) => h.id)).toEqual(["h-dev", "h-dev2"]);
    expect(sections[2]!.hosts).toEqual([]);
    expect(sections[3]!.hosts).toEqual([]);
    expect(sections[4]!.hosts.map((h) => h.id)).toEqual(["h-free", "h-ghost"]);
    expect(sections[0]!.groupId).toBeNull();
    expect(sections[1]!.groupId).toBe("g-dev");
    expect(sections[1]!.groupUpdatedAt).toBe(100);
  });

  it("没有任何收藏时不生成收藏分组；无主机时返回空数组（分组仍可在有主机时显示）", () => {
    const sections = buildSidebarTree(
      [host({ id: "h-1", groupId: "g-dev" })],
      [group("g-dev", "开发环境")],
      FILTERS,
    );
    expect(sections.map((section) => section.kind)).toEqual(["group"]);
    expect(buildSidebarTree([], [group("g-dev", "开发环境")], FILTERS)).toEqual([
      expect.objectContaining({ kind: "group", title: "开发环境", hosts: [] }),
    ]);
  });

  it("favoritesOnly 只保留收藏分组（含匹配搜索的收藏）", () => {
    const sections = buildSidebarTree(hosts, groups, {
      ...FILTERS,
      favoritesOnly: true,
    });
    expect(sections).toHaveLength(1);
    expect(sections[0]!.kind).toBe("favorites");
    expect(sections[0]!.hosts.map((h) => h.id)).toEqual(["h-prod"]);
    expect(
      buildSidebarTree(hosts, groups, { ...FILTERS, favoritesOnly: true, text: "10.10" }),
    ).toEqual([]);
  });
});

describe("左侧主机树：搜索与排序（RT-05-03/04）", () => {
  const hosts = [
    host({
      id: "h-a",
      name: "生产 Web",
      address: "10.10.10.10",
      port: 2222,
      username: "deploy",
      tagsJson: '["prod","web"]',
      favorite: true,
      lastConnectedAt: 200,
    }),
    host({
      id: "h-b",
      name: "Database",
      address: "10.10.10.11",
      port: 22,
      username: "root",
      tagsJson: '["db"]',
      hasSavedPassword: false,
      lastConnectedAt: 300,
    }),
    host({
      id: "h-c",
      name: "Legacy",
      address: "192.168.1.20",
      port: 22,
      username: "ops",
      tagsJson: "not-json",
      hasSavedPassword: false,
      lastConnectedAt: null,
    }),
  ];

  it("搜索匹配名称/地址/用户名/标签/端口，不区分大小写；多关键词需全部命中", () => {
    expect(hostMatchesText(hosts[0]!, "web")).toBe(true);
    expect(hostMatchesText(hosts[0]!, "10.10.10.10")).toBe(true);
    expect(hostMatchesText(hosts[0]!, "deploy")).toBe(true);
    expect(hostMatchesText(hosts[0]!, "prod")).toBe(true);
    expect(hostMatchesText(hosts[0]!, "2222")).toBe(true);
    expect(hostMatchesText(hosts[0]!, "prod web")).toBe(true);
    expect(hostMatchesText(hosts[0]!, "prod db")).toBe(false);
    expect(hostMatchesText(hosts[0]!, "   ")).toBe(true);
    // 旧式非 JSON 标签文本也参与搜索。
    expect(hostMatchesText(hosts[2]!, "not-json")).toBe(true);
  });

  it("搜索过滤所有分组/收藏；无匹配时返回空", () => {
    const sections = buildSidebarTree(hosts, [], { ...FILTERS, text: "prod" });
    expect(sections.map((section) => section.kind)).toEqual(["favorites"]);
    expect(sections[0]!.hosts.map((h) => h.id)).toEqual(["h-a"]);
    expect(buildSidebarTree(hosts, [], { ...FILTERS, text: "zzz" })).toEqual([]);
  });

  it("排序：默认按地址；支持名称/端口/用户名/最近连接/收藏与降序；相同值按 id 稳定", () => {
    const byAddress = buildSidebarTree(hosts, [], FILTERS);
    expect(byAddress.map((s) => s.hosts.map((h) => h.id))).toEqual([["h-a"], ["h-b", "h-c"]]);

    const byNameDesc = buildSidebarTree(hosts, [], {
      ...FILTERS,
      sortField: "name",
      descending: true,
    });
    // 收藏组 h-a；未分组按名称降序：Legacy(h-c) > Database(h-b)。
    expect(byNameDesc.map((s) => s.hosts.map((h) => h.id))).toEqual([["h-a"], ["h-c", "h-b"]]);

    const byPort = buildSidebarTree(hosts, [], { ...FILTERS, sortField: "port" });
    expect(byPort[1]!.hosts.map((h) => h.id)).toEqual(["h-b", "h-c"]);

    const byLast = buildSidebarTree(hosts, [], {
      ...FILTERS,
      sortField: "last_connected",
      descending: true,
    });
    expect(byLast[1]!.hosts.map((h) => h.id)).toEqual(["h-b", "h-c"]);

    // tiebreak：相同地址时按 id 升序（即使 descending）。
    const same = [host({ id: "h-z", address: "1.1.1.1" }), host({ id: "h-a", address: "1.1.1.1" })];
    const sorted = buildSidebarTree(same, [], { ...FILTERS, descending: true });
    expect(sorted[0]!.hosts.map((h) => h.id)).toEqual(["h-a", "h-z"]);
    expect(compareHosts(same[0]!, same[1]!, "address", true)).toBeGreaterThan(0);
  });

  it("displayHostAddress：IPv6 加方括号，IPv4/主机名原样；hostSubtitle 合理回退", () => {
    expect(displayHostAddress("10.0.0.1")).toBe("10.0.0.1");
    expect(displayHostAddress("2001:db8::1")).toBe("[2001:db8::1]");
    expect(displayHostAddress("[2001:db8::1]")).toBe("[2001:db8::1]");
    expect(hostSubtitle(host({ id: "h", address: "10.0.0.1", name: "生产 Web" }))).toBe("生产 Web");
    expect(hostSubtitle(host({ id: "h", address: "10.0.0.1", name: "10.0.0.1", username: "root" }))).toBe(
      "root@10.0.0.1",
    );
  });
});
