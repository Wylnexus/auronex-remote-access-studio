//! Frontend display state only; the Rust backend remains the authoritative
//! source of host data (PROJECT_STRUCTURE §4). Selection is explicit: a
//! search/filter change never widens or alters what the user selected.

import type { HostView, SortField } from "../services/tauri_api/hosts";

export interface HostListFilters {
  text: string;
  favoriteOnly: boolean;
  sortField: SortField;
  descending: boolean;
}

export const DEFAULT_FILTERS: HostListFilters = {
  text: "",
  favoriteOnly: false,
  sortField: "name",
  descending: false,
};

/** Returns a new filter set with `changes` applied; input is untouched. */
export function withFilters(
  current: HostListFilters,
  changes: Partial<HostListFilters>,
): HostListFilters {
  return { ...current, ...changes };
}

/**
 * Keeps only selections that are still visible, but never *adds* any:
 * changing a search or group cannot silently broaden the batch target set
 * (RT-05-08). Callers pass the ids currently selected and the visible ids.
 */
export function reconcileSelection(
  selected: ReadonlySet<string>,
  visibleIds: ReadonlySet<string>,
): Set<string> {
  const next = new Set<string>();
  for (const id of selected) {
    if (visibleIds.has(id)) next.add(id);
  }
  return next;
}

/** Version pairs for exactly the explicit selection, in stable id order. */
export function selectionTargets(
  hosts: readonly HostView[],
  selected: ReadonlySet<string>,
): Array<[string, number]> {
  return hosts
    .filter((host) => selected.has(host.id))
    .map((host) => [host.id, host.updatedAt] as [string, number])
    .sort((a, b) => a[0].localeCompare(b[0]));
}

/** Formats a last-connected timestamp for display; null stays as a dash. */
export function formatLastConnected(at: number | null): string {
  if (at === null) return "—";
  const date = new Date(at * 1000);
  return Number.isNaN(date.getTime()) ? "—" : date.toLocaleString();
}
