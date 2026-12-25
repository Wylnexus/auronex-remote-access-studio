import { describe, expect, it } from "vitest";
import {
  DEFAULT_FILTERS,
  reconcileSelection,
  selectionTargets,
  withFilters,
  formatLastConnected,
} from "../stores/hostList";
import type { HostView } from "../services/tauri_api/hosts";

function host(id: string, updatedAt: number): HostView {
  return {
    id,
    name: id,
    groupId: null,
    address: "10.0.0.1",
    port: 22,
    username: "u",
    tagsJson: "[]",
    hasSavedPassword: false,
    favorite: false,
    lastConnectedAt: null,
    updatedAt,
  };
}

describe("host list display state", () => {
  it("filter updates never mutate the previous value", () => {
    const next = withFilters(DEFAULT_FILTERS, { favoriteOnly: true });
    expect(next.favoriteOnly).toBe(true);
    expect(DEFAULT_FILTERS.favoriteOnly).toBe(false);
  });

  it("reconcile only removes stale selections, never adds hosts", () => {
    const selected = new Set(["h-1", "h-2"]);
    const visible = new Set(["h-2", "h-3"]);
    const result = reconcileSelection(selected, visible);
    expect([...result]).toEqual(["h-2"]);
    expect(result.has("h-3")).toBe(false);
  });

  it("selection targets use exactly the selected ids with their versions", () => {
    const hosts = [host("h-2", 200), host("h-1", 100), host("h-3", 300)];
    const targets = selectionTargets(hosts, new Set(["h-1", "h-3"]));
    expect(targets).toEqual([
      ["h-1", 100],
      ["h-3", 300],
    ]);
  });

  it("formats an unknown connection time as a dash", () => {
    expect(formatLastConnected(null)).toBe("—");
    expect(formatLastConnected(-1)).not.toBe("—");
  });
});
